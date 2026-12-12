//! Read-only conditions for a single semantic control in a named session or workspace.

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::events::{self, EventKind, Subscription};
use super::{MAX_SEMANTIC_ELEMENT, semantic_probe_in, validate_semantic_identity};

mod embedded;
pub(crate) use embedded::{EmbeddedWaits, SemanticMismatch, assert_embedded};

/// A state of the current control, not the name of an event that may have happened earlier.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum, schemars::JsonSchema,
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
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SemanticMatch {
    pub control: String,
    pub state: SemanticState,
    pub pane: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub element: Option<u64>,
}

#[derive(Clone, Copy)]
struct Condition<'a> {
    control: &'a str,
    state: SemanticState,
    element: Option<u64>,
}

impl Condition<'_> {
    fn validate(self, timeout: Duration) -> Result<()> {
        validate_semantic_identity(self.control, self.element)?;
        ensure!(
            self.state != SemanticState::Absent || self.element.is_none(),
            "absent cannot be combined with an element guard"
        );
        ensure!(
            (Duration::from_millis(1)..=Duration::from_secs(30)).contains(&timeout),
            "semantic condition timeout must be between 1 and 30000 milliseconds"
        );
        Ok(())
    }

    fn check(self, pane: u32, observed: Observation) -> Result<Option<SemanticMatch>> {
        let element = match observed {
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
                        "stale semantic control {:?}: expected element {expected}, observed {element}",
                        self.control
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
        Ok(Some(SemanticMatch {
            control: self.control.to_owned(),
            state: self.state,
            pane,
            element,
        }))
    }
}

impl fmt::Display for Condition<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use clap::ValueEnum;
        let state = self.state.to_possible_value().unwrap();
        write!(f, "control {:?} to be {}", self.control, state.get_name())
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

// Borrow only the fields used for matching. Never include labels, snapshot data or
// deserializer diagnostics containing arbitrary provider output in a mismatch.
fn observe(snapshot: Option<&Value>, control: &str) -> Result<Observation> {
    #[derive(Deserialize)]
    struct Node<'a> {
        id: &'a str,
        element: u64,
        disabled: bool,
        focused: bool,
    }
    let Some(snapshot) = snapshot else {
        return Ok(Observation::NoProvider);
    };
    ensure!(
        snapshot["format"] == "terma-semantic-snapshot-v1",
        "semantic conditions require terma-semantic-snapshot-v1"
    );
    let nodes = snapshot["nodes"]
        .as_array()
        .context("semantic snapshot is missing its nodes array")?;
    let mut observed = Observation::Absent;
    for value in nodes {
        let node = Node::deserialize(value)
            .ok()
            .context("invalid semantic node: expected id, element, disabled and focused")?;
        ensure!(
            !node.id.is_empty() && node.element <= MAX_SEMANTIC_ELEMENT,
            "invalid semantic node identity"
        );
        if node.id == control {
            ensure!(
                matches!(observed, Observation::Absent),
                "ambiguous semantic control {control:?}: duplicate ID"
            );
            observed = Observation::Present {
                element: node.element,
                disabled: node.disabled,
                focused: node.focused,
            };
        }
    }
    Ok(observed)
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
    let condition = Condition {
        control,
        state,
        element,
    };
    condition.validate(timeout)?;
    let probe = semantic_probe_in(name, window, pane, timeout)?;
    let observed = observe(probe.snapshot.as_ref(), control)?;
    condition.check(probe.pane, observed)?.with_context(|| {
        format!(
            "semantic assertion failed in pane {}: expected {condition}; observed {observed}",
            probe.pane
        )
    })
}

/// Wait for a snapshot that satisfies the condition. Requires a Tokio runtime with I/O and time.
/// The first read resolves the pane. Later changes in workspace selection cannot redirect the wait.
/// Dropping the future drops its event subscription.
pub async fn wait_semantic_in(
    name: &str,
    mut window: Option<String>,
    mut pane: Option<u32>,
    state: SemanticState,
    control: &str,
    element: Option<u64>,
    timeout: Duration,
) -> Result<SemanticMatch> {
    let condition = Condition {
        control,
        state,
        element,
    };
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
            let observed = observe(probe.snapshot.as_ref(), control)?;
            last = Some(observed);
            if let Some(matched) = condition.check(probe.pane, observed)? {
                return Ok(matched);
            }
            ensure!(
                probe.snapshot.is_none() || probe.events,
                "expected {condition}; observed {observed}; provider lacks semantic.events for further changes"
            );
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
            Some(state) => bail!("timed out waiting for {condition}; last observed {state}"),
            None => bail!("timed out waiting for {condition} before the first snapshot"),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn snapshot(nodes: Value) -> Value {
        json!({"format":"terma-semantic-snapshot-v1", "nodes":nodes})
    }

    #[test]
    fn only_a_provider_can_confirm_absence_and_missing_is_not_unfocused() {
        let absent = Condition {
            control: "search",
            state: SemanticState::Absent,
            element: None,
        };
        let unavailable = observe(None, "search").unwrap();
        assert!(absent.check(1, unavailable).unwrap().is_none());
        let empty = observe(Some(&snapshot(json!([]))), "search").unwrap();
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
        let condition = Condition {
            control: "submit",
            state: SemanticState::Enabled,
            element: Some(12),
        };
        let tree = snapshot(json!([
            {"id":"Submit","element":12,"focused":true,"disabled":false},
            {"id":"submit","element":13,"focused":false,"disabled":false}
        ]));
        let state = observe(Some(&tree), condition.control).unwrap();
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
            let error = observe(Some(&value), "save").unwrap_err();
            assert!(!format!("{error:#}").contains("PRIVATE"));
        }
    }
}
