//! Resolve controls and check their current state without polling the terminal.

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::events::{self, EventKind, Subscription};
use super::{
    MAX_SEMANTIC_ELEMENT, SemanticAction, SemanticActionResult, SemanticProbe, Session,
    semantic_probe_in, validate_semantic_identity,
};

mod collection;
mod embedded;
mod selector;
pub(crate) use collection::query_embedded;
pub use collection::{
    SemanticCollection, SemanticCountMatch, SemanticItem, assert_count_in, query_semantic_in,
    wait_count_in,
};
pub(crate) use embedded::{EmbeddedWaits, assert_embedded};
use selector::{MatchTrace, Node};
pub use selector::{SemanticQuery, SemanticRelative, SemanticScope, SemanticSelector};

/// A state of the current control, not the name of an event that may have happened earlier.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    clap::ValueEnum,
    schemars::JsonSchema,
    ts_rs::TS,
)]
#[serde(rename_all = "lowercase")]
pub enum SemanticState {
    /// Present in the semantic tree, even if disabled.
    Available,
    /// Missing from a real provider snapshot.
    Absent,
    Enabled,
    Disabled,
    Focused,
    /// Present but not focused.
    Unfocused,
}

/// The observed pane and element can guard a subsequent semantic action.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
pub struct SemanticMatch {
    pub control: String,
    pub state: SemanticState,
    pub pane: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub element: Option<u64>,
}

/// Only a selector that matched `absent` lacks a resolved control ID.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
pub struct QueryMatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub control: Option<String>,
    pub state: SemanticState,
    pub pane: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub element: Option<u64>,
}

impl QueryMatch {
    fn identified(self) -> Result<SemanticMatch> {
        Ok(SemanticMatch {
            control: self.control.context("missing exact control ID")?,
            state: self.state,
            pane: self.pane,
            element: self.element,
        })
    }
}

#[derive(Clone, Copy)]
struct Condition<'a> {
    query: &'a SemanticQuery,
    state: SemanticState,
    element: Option<u64>,
}

impl Condition<'_> {
    fn validate(self, timeout: Duration) -> Result<()> {
        self.query.validate()?;
        super::validate_semantic_element(self.element)?;
        ensure!(
            self.state != SemanticState::Absent || self.element.is_none(),
            "absent cannot be combined with an element guard"
        );
        validate_read_timeout(timeout)
    }

    fn check(self, pane: u32, reading: Reading<'_>) -> Result<Option<QueryMatch>> {
        let element = match reading.observed {
            Observation::NoProvider => return Ok(None),
            Observation::Absent if self.state == SemanticState::Absent => None,
            Observation::Absent => return Ok(None),
            Observation::Present {
                element,
                disabled,
                focused,
            } => {
                if let Some(expected) = self.element {
                    ensure!(
                        element == expected,
                        "stale semantic {}: expected element {expected}, observed {element} in pane {pane}{}",
                        self.query,
                        reading.trace
                    );
                }
                let matches = match self.state {
                    SemanticState::Available => true,
                    SemanticState::Absent => false,
                    SemanticState::Enabled => !disabled,
                    SemanticState::Disabled => disabled,
                    SemanticState::Focused => focused,
                    SemanticState::Unfocused => !focused,
                };
                if !matches {
                    return Ok(None);
                }
                Some(element)
            }
        };
        Ok(Some(QueryMatch {
            control: reading.control.map(str::to_owned),
            state: self.state,
            pane,
            element,
        }))
    }
}

pub(super) fn validate_read_timeout(timeout: Duration) -> Result<()> {
    ensure!(
        (Duration::from_millis(1)..=Duration::from_secs(30)).contains(&timeout),
        "semantic read timeout must be between 1 and 30000 milliseconds"
    );
    Ok(())
}

impl fmt::Display for Condition<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use clap::ValueEnum;
        let state = self.state.to_possible_value().unwrap();
        write!(f, "{} to be {}", self.query, state.get_name())?;
        if let Some(element) = self.element {
            write!(f, " with element {element}")?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
enum Observation {
    NoProvider,
    Absent,
    Present {
        element: u64,
        disabled: bool,
        focused: bool,
    },
}

impl fmt::Display for Observation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoProvider => f.write_str("no connected semantic provider"),
            Self::Absent => f.write_str("absent"),
            Self::Present {
                element,
                disabled,
                focused,
            } => write!(
                f,
                "element {element}, {}, {}",
                if *disabled { "disabled" } else { "enabled" },
                if *focused { "focused" } else { "unfocused" }
            ),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Reading<'a> {
    control: Option<&'a str>,
    observed: Observation,
    trace: MatchTrace,
}

fn nodes(snapshot: &Value) -> Result<&[Value]> {
    ensure!(
        snapshot["format"] == "terma-semantic-snapshot-v1",
        "semantic conditions require terma-semantic-snapshot-v1"
    );
    snapshot["nodes"]
        .as_array()
        .map(Vec::as_slice)
        .context("semantic snapshot is missing its nodes array")
}

fn observe<'a>(snapshot: Option<&'a Value>, query: &'a SemanticQuery) -> Result<Reading<'a>> {
    let Some(snapshot) = snapshot else {
        return Ok(Reading {
            control: None,
            observed: Observation::NoProvider,
            trace: MatchTrace::default(),
        });
    };
    let values = nodes(snapshot)?;
    let (control, matched, trace) = match query {
        SemanticQuery::Control(id) => (
            Some(id.as_str()),
            Node::by_id(values, id)?,
            MatchTrace::default(),
        ),
        SemanticQuery::Selector(selector) => {
            let (matched, trace) = selector.resolve(values)?;
            (matched.map(|node| node.id), matched, trace)
        }
    };
    Ok(Reading {
        control,
        observed: matched.map_or(Observation::Absent, Node::observation),
        trace,
    })
}

/// Check one snapshot without waiting for a transition. A missing provider is not an empty tree.
pub fn assert_semantic_in(
    name: &str,
    window: Option<String>,
    pane: Option<u32>,
    state: SemanticState,
    control: &str,
    element: Option<u64>,
    timeout: Duration,
) -> Result<SemanticMatch> {
    let query = SemanticQuery::Control(control.to_owned());
    assert_query_in(name, window, pane, state, &query, element, timeout)?.identified()
}

/// Resolve the target in one fresh snapshot. A missing provider cannot prove absence.
pub fn assert_query_in(
    name: &str,
    window: Option<String>,
    pane: Option<u32>,
    state: SemanticState,
    query: &SemanticQuery,
    element: Option<u64>,
    timeout: Duration,
) -> Result<QueryMatch> {
    let condition = WaitCondition {
        query,
        expected: WaitFor::State(state, element),
    };
    match condition.assert_with(timeout, || semantic_probe_in(name, window, pane, timeout))? {
        WaitReceipt::State(receipt) => Ok(receipt),
        WaitReceipt::Count(_) => unreachable!("state assertions only produce state receipts"),
    }
}

#[derive(Clone, Copy)]
pub(crate) enum WaitFor {
    State(SemanticState, Option<u64>),
    Count(u32),
}

#[derive(Serialize)]
#[serde(untagged)]
pub(crate) enum WaitReceipt {
    State(QueryMatch),
    Count(SemanticCountMatch),
}

#[derive(Clone, Copy)]
struct WaitCondition<'a> {
    query: &'a SemanticQuery,
    expected: WaitFor,
}

impl fmt::Display for WaitCondition<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.expected {
            WaitFor::State(state, element) => Condition {
                query: self.query,
                state,
                element,
            }
            .fmt(f),
            WaitFor::Count(count) => write!(f, "count {count}"),
        }
    }
}

#[derive(Clone, Copy)]
enum Last {
    State(Observation, MatchTrace),
    Count(usize, MatchTrace),
}

impl fmt::Display for Last {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::State(state, trace) => write!(f, "{state}{trace}"),
            Self::Count(count, trace) => write!(f, "count {count}{trace}"),
        }
    }
}

/// Only assertion facts may cross into redacted evidence. Do not serialize a
/// query, provider node, diagnostic string or error chain into this payload.
#[derive(Clone, Copy, Debug, Serialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(crate) enum SemanticObservation {
    Count {
        count: usize,
    },
    Absent,
    Present {
        element: u64,
        disabled: bool,
        focused: bool,
    },
}

#[derive(Debug)]
pub(crate) struct SemanticMismatch {
    message: String,
    pub observed: SemanticObservation,
}

impl fmt::Display for SemanticMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SemanticMismatch {}

impl WaitCondition<'_> {
    fn validate(self, timeout: Duration) -> Result<()> {
        match self.expected {
            WaitFor::State(state, element) => Condition {
                query: self.query,
                state,
                element,
            }
            .validate(timeout),
            WaitFor::Count(_) => {
                self.query.validate()?;
                validate_read_timeout(timeout)
            }
        }
    }

    // Keep only numeric evidence from this snapshot. A wait must not retain
    // provider data or issue another read just to explain a timeout.
    fn inspect(self, probe: &SemanticProbe) -> Result<(Option<WaitReceipt>, Last)> {
        let Some(snapshot) = probe.snapshot.as_ref() else {
            return Ok((
                None,
                Last::State(Observation::NoProvider, MatchTrace::default()),
            ));
        };
        let pane = probe.pane;
        let query = self.query;
        Ok(match self.expected {
            WaitFor::State(state, element) => {
                let condition = Condition {
                    query,
                    state,
                    element,
                };
                let reading = observe(Some(snapshot), query)?;
                (
                    condition.check(pane, reading)?.map(WaitReceipt::State),
                    Last::State(reading.observed, reading.trace),
                )
            }
            WaitFor::Count(count) => {
                let (result, trace) = collection::collect(query, true, pane, snapshot)?;
                let actual = result.count;
                let matched = (actual == count as usize)
                    .then_some(WaitReceipt::Count(SemanticCountMatch { pane, count }));
                (matched, Last::Count(actual, trace))
            }
        })
    }

    fn assert_with(
        self,
        timeout: Duration,
        read: impl FnOnce() -> Result<SemanticProbe>,
    ) -> Result<WaitReceipt> {
        self.validate(timeout)?;
        let deadline = Instant::now() + timeout;
        let probe = read()?;
        let (matched, observed) = self.inspect(&probe)?;
        ensure!(
            Instant::now() < deadline,
            "semantic assertion deadline expired"
        );
        if let Some(receipt) = matched {
            return Ok(receipt);
        }
        let message = format!(
            "semantic assertion failed in pane {}: expected {self}; observed {observed}",
            probe.pane
        );
        // A missing provider or guarded element is not evidence that a
        // negated matcher passed. Only genuine mismatches are invertible.
        let observed = match (self.expected, observed) {
            (_, Last::State(Observation::NoProvider, _))
            | (WaitFor::State(_, Some(_)), Last::State(Observation::Absent, _)) => bail!(message),
            (_, Last::State(Observation::Absent, _)) => SemanticObservation::Absent,
            (
                _,
                Last::State(
                    Observation::Present {
                        element,
                        disabled,
                        focused,
                    },
                    _,
                ),
            ) => SemanticObservation::Present {
                element,
                disabled,
                focused,
            },
            (_, Last::Count(count, _)) => SemanticObservation::Count { count },
        };
        Err(SemanticMismatch { message, observed }.into())
    }

    fn timeout(self, pane: u32, last: Last) -> anyhow::Error {
        anyhow::anyhow!("timed out waiting for {self}; last observed {last} in pane {pane}")
    }

    fn evaluate(self, probe: &SemanticProbe) -> Result<(Option<WaitReceipt>, Last)> {
        let (matched, observed) = self.inspect(probe)?;
        ensure!(
            matched.is_some() || probe.events || probe.snapshot.is_none(),
            "expected {self}; observed {observed} in pane {}; provider lacks semantic.events for further changes",
            probe.pane
        );
        Ok((matched, observed))
    }
}

/// Wait for a snapshot that satisfies the condition. Requires a Tokio runtime with I/O and time.
/// The first read resolves the pane. Later changes in workspace selection cannot redirect the wait.
/// Dropping the future drops its event subscription.
pub async fn wait_semantic_in(
    name: &str,
    window: Option<String>,
    pane: Option<u32>,
    state: SemanticState,
    control: &str,
    element: Option<u64>,
    timeout: Duration,
) -> Result<SemanticMatch> {
    let query = SemanticQuery::Control(control.to_owned());
    wait_query_in(name, window, pane, state, &query, element, timeout)
        .await?
        .identified()
}

/// Re-resolve the query on each semantic wakeup, bound to the original pane.
pub async fn wait_query_in(
    name: &str,
    window: Option<String>,
    pane: Option<u32>,
    state: SemanticState,
    query: &SemanticQuery,
    element: Option<u64>,
    timeout: Duration,
) -> Result<QueryMatch> {
    let condition = WaitCondition {
        query,
        expected: WaitFor::State(state, element),
    };
    match wait_for(name, window, pane, condition, timeout).await? {
        WaitReceipt::State(receipt) => Ok(receipt),
        WaitReceipt::Count(_) => unreachable!("state waits only produce state matches"),
    }
}

async fn wait_for(
    name: &str,
    mut window: Option<String>,
    mut pane: Option<u32>,
    condition: WaitCondition<'_>,
    timeout: Duration,
) -> Result<WaitReceipt> {
    condition.validate(timeout)?;
    let deadline = Instant::now() + timeout;
    let name: Arc<str> = name.into();
    let mut last = None;
    let wait = async {
        let mut stream: Option<Subscription> = None;
        loop {
            let session = Arc::clone(&name);
            let window = window.take();
            let probe = tokio::task::spawn_blocking(move || {
                let remaining = deadline.saturating_duration_since(Instant::now());
                ensure!(
                    !remaining.is_zero(),
                    "semantic observation deadline expired"
                );
                semantic_probe_in(&session, window, pane, remaining)
            })
            .await
            .context("semantic observation worker failed")??;
            let (matched, observed) = condition.evaluate(&probe)?;
            last = Some((probe.pane, observed));
            if let Some(matched) = matched {
                return Ok(matched);
            }
            // Don't hold the provider's private snapshot while the stream is idle.
            drop(probe.snapshot);
            if let Some(stream) = &mut stream {
                // Events are wakeups, not proof: multiple changes may have been coalesced.
                match stream.next_event().await?.kind {
                    EventKind::Semantic => {}
                    EventKind::Closed | EventKind::Exit | EventKind::Removed => {
                        bail!("pane {} closed while waiting for {condition}", probe.pane)
                    }
                    _ => bail!("unexpected event while waiting for {condition}"),
                }
            } else {
                // Recheck after the ready boundary, before waiting. This closes the gap
                // between the initial observation and subscribing, even on an existing watch.
                pane = Some(probe.pane);
                stream = Some(events::subscribe_semantic(&name, None, pane).await?.0);
            }
        }
    };
    match tokio::time::timeout_at(deadline.into(), wait).await {
        Ok(result) if Instant::now() < deadline => result,
        _ => match last {
            Some((pane, state)) => Err(condition.timeout(pane, state)),
            None => bail!("timed out waiting for {condition} before the first snapshot"),
        },
    }
}

/// Select and act in the target daemon, without a second lookup of the active pane.
pub fn action_query_in(
    name: &str,
    window: Option<String>,
    pane: Option<u32>,
    action: SemanticAction,
    query: &SemanticQuery,
    element: Option<u64>,
    timeout: Duration,
) -> Result<SemanticActionResult> {
    match query {
        SemanticQuery::Control(id) => {
            super::semantic_action_in(name, window, pane, action, id, element, timeout)
        }
        SemanticQuery::Selector(selector) => super::semantic_selector_action_in(
            name, window, pane, action, selector, element, timeout,
        ),
    }
}

pub(crate) fn act_on_selector(
    session: &mut Session,
    action: SemanticAction,
    selector: &SemanticSelector,
    element: Option<u64>,
    timeout: Duration,
) -> Result<SemanticActionResult> {
    super::validate_semantic_selector_action(selector, element, timeout)?;
    session.with_action_host(|host, pump| {
        host.selector_action(action, timeout, pump, |snapshot| {
            let (matched, trace) = selector.resolve(nodes(snapshot)?)?;
            let node = matched
                .with_context(|| format!("no control matches the semantic selector{trace}"))?;
            if let Some(expected) = element {
                ensure!(
                    expected == node.element,
                    "stale semantic control: expected element {expected}, observed {}{trace}",
                    node.element
                );
            }
            Ok((node.id, node.element))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn snapshot(nodes: Value) -> Value {
        json!({"format":"terma-semantic-snapshot-v1", "nodes":nodes})
    }

    #[test]
    fn a_disconnected_provider_cannot_report_zero_or_reuse_an_old_match() {
        let query = SemanticQuery::Selector(
            serde_json::from_value(json!({
                "role":"PRIVATE-ROLE","name":"PRIVATE-NAME"
            }))
            .unwrap(),
        );
        let condition = WaitCondition {
            query: &query,
            expected: WaitFor::Count(0),
        };
        let mut probe = SemanticProbe {
            pane: 7,
            events: true,
            snapshot: Some(snapshot(json!([
                {"id":"PRIVATE-ID","role":"PRIVATE-ROLE","label":"PRIVATE-NAME",
                 "element":1,"disabled":false,"focused":false}
            ]))),
        };
        let (receipt, last) = condition.evaluate(&probe).unwrap();
        assert!(receipt.is_none());
        let message = condition.timeout(probe.pane, last).to_string();
        assert!(message.contains("last observed count 1"));
        assert!(message.contains("pane 7") && message.contains("name 1"));
        assert!(!message.contains("PRIVATE"));

        probe.snapshot = None;
        probe.events = false;
        let (receipt, last) = condition.evaluate(&probe).unwrap();
        assert!(receipt.is_none());
        let disconnected = condition.timeout(probe.pane, last).to_string();
        assert!(disconnected.contains("no connected semantic provider"));
        assert!(!disconnected.contains("target:"));
        let error = condition
            .assert_with(Duration::from_secs(1), || Ok(probe))
            .err()
            .unwrap();
        assert!(!error.is::<SemanticMismatch>());
    }

    #[test]
    fn snapshot_only_providers_can_satisfy_but_cannot_wait_for_a_change() {
        let query = SemanticQuery::Control("search".into());
        let mut probe = SemanticProbe {
            pane: 7,
            events: false,
            snapshot: Some(snapshot(json!([
                {"id":"search","element":1,"disabled":false,"focused":false}
            ]))),
        };
        for expected in [
            WaitFor::Count(1),
            WaitFor::State(SemanticState::Enabled, None),
        ] {
            let condition = WaitCondition {
                query: &query,
                expected,
            };
            assert!(condition.evaluate(&probe).unwrap().0.is_some());
        }
        for expected in [
            WaitFor::Count(0),
            WaitFor::State(SemanticState::Disabled, None),
        ] {
            let condition = WaitCondition {
                query: &query,
                expected,
            };
            probe.events = false;
            assert!(
                condition
                    .evaluate(&probe)
                    .err()
                    .unwrap()
                    .to_string()
                    .contains("lacks semantic.events")
            );
            let error = condition
                .assert_with(Duration::from_secs(1), || {
                    Ok(SemanticProbe {
                        pane: probe.pane,
                        events: false,
                        snapshot: probe.snapshot.clone(),
                    })
                })
                .err()
                .unwrap();
            assert!(error.is::<SemanticMismatch>());
            probe.events = true;
            assert!(condition.evaluate(&probe).unwrap().0.is_none());
        }
    }

    #[test]
    fn only_a_provider_can_confirm_absence_and_missing_is_not_unfocused() {
        let query = SemanticQuery::Control("search".into());
        let absent = Condition {
            query: &query,
            state: SemanticState::Absent,
            element: None,
        };
        let unavailable = observe(None, &query).unwrap();
        assert!(absent.check(1, unavailable).unwrap().is_none());
        let tree = snapshot(json!([]));
        let empty = observe(Some(&tree), &query).unwrap();
        let receipt = absent.check(1, empty).unwrap().unwrap();
        assert_eq!(
            serde_json::to_value(receipt).unwrap(),
            json!({"control":"search","state":"absent","pane":1})
        );
        for state in [
            SemanticState::Unfocused,
            SemanticState::Disabled,
            SemanticState::Enabled,
        ] {
            let condition = Condition { state, ..absent };
            assert!(condition.check(1, empty).unwrap().is_none());
        }
    }

    #[test]
    fn a_replacement_fails_the_guard_even_when_its_state_matches() {
        let query = SemanticQuery::Control("submit".into());
        let condition = Condition {
            query: &query,
            state: SemanticState::Enabled,
            element: Some(12),
        };
        let tree = snapshot(json!([
            {"id":"Submit","element":12,"focused":true,"disabled":false},
            {"id":"submit","element":13,"focused":false,"disabled":false}
        ]));
        let state = observe(Some(&tree), &query).unwrap();
        assert!(
            condition
                .check(0, state)
                .unwrap_err()
                .to_string()
                .contains("expected element 12, observed 13")
        );
        let by_id = Condition {
            element: None,
            ..condition
        };
        assert_eq!(by_id.check(0, state).unwrap().unwrap().element, Some(13));
    }

    #[test]
    fn invalid_or_ambiguous_snapshots_cannot_establish_state_or_leak_labels() {
        let node =
            json!({"id":"save","element":4,"focused":false,"disabled":true,"label":"PRIVATE"});
        for value in [
            Value::Null,
            json!({"nodes":[]}),
            snapshot(json!([node, node])),
            snapshot(json!([{"id":"save","element":3,"focused":"PRIVATE","disabled":false}])),
            snapshot(json!([{"element":4,"focused":false,"disabled":false}])),
        ] {
            let error = observe(Some(&value), &SemanticQuery::Control("save".into())).unwrap_err();
            assert!(!format!("{error:#}").contains("PRIVATE"));
        }
    }

    #[test]
    fn scope_is_unique_before_descendant_state_or_element_checks() {
        let tree = snapshot(json!([
            {"id":"first","parent":"dialog1","role":"button","label":"PRIVATE","element":3,"focused":true,"disabled":false},
            {"id":"dialog1","role":"dialog","label":"Account","element":1,"focused":false,"disabled":false},
            {"id":"dialog2","role":"dialog","label":"Settings","element":2,"focused":false,"disabled":false},
            {"id":"second","parent":"dialog2","role":"button","label":"PRIVATE","element":4,"focused":false,"disabled":true}
        ]));
        for selector in [
            json!({"name":"PRIVATE"}),
            json!({"role":"button","within":[{"role":"dialog"}]}),
        ] {
            let query = SemanticQuery::Selector(serde_json::from_value(selector).unwrap());
            let error = observe(Some(&tree), &query).unwrap_err().to_string();
            assert!(error.contains("ambiguous"));
            assert!(!error.contains("PRIVATE"));
        }
        let query = SemanticQuery::Selector(
            serde_json::from_value(json!({
                "role":"button","name":"PRIVATE","within":[{"role":"dialog","name":"Account"}]
            }))
            .unwrap(),
        );
        let reading = observe(Some(&tree), &query).unwrap();
        assert_eq!(reading.control, Some("first"));
        let condition = Condition {
            query: &query,
            state: SemanticState::Enabled,
            element: Some(4),
        };
        assert!(
            condition
                .check(1, reading)
                .unwrap_err()
                .to_string()
                .contains("stale")
        );
    }

    #[test]
    fn malformed_hierarchies_cannot_prove_absence() {
        let query = SemanticQuery::Selector(SemanticSelector {
            role: Some("textbox".into()),
            ..Default::default()
        });
        for parent in ["missing", "root"] {
            let tree = snapshot(json!([
                {"id":"root","parent":parent,"role":"dialog","element":1,"focused":false,"disabled":false}
            ]));
            assert!(
                observe(Some(&tree), &query)
                    .unwrap_err()
                    .to_string()
                    .contains("parent")
            );
        }
        let empty = snapshot(json!([]));
        let absence = Condition {
            query: &query,
            state: SemanticState::Absent,
            element: None,
        };
        let result = absence
            .check(7, observe(Some(&empty), &query).unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            json!({"pane":7,"state":"absent"})
        );
    }
}
