use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    MatchTrace, Node, SemanticQuery, Session, WaitCondition, WaitFor, WaitReceipt, nodes,
    semantic_probe_in, validate_read_timeout, wait_for,
};
use crate::session::SemanticProbe;

/// Matches from one provider snapshot, in the order of its node array.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
pub struct SemanticCollection {
    pub pane: u32,
    pub count: usize,
    /// Omitted for count-only queries, empty for a list with no matches.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub items: Option<Vec<SemanticItem>>,
}

/// The identity and state of a match, without application labels or content.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
pub struct SemanticItem {
    pub control: String,
    pub element: u64,
    pub disabled: bool,
    pub focused: bool,
}

/// A successful exact-count condition in one pane.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
pub struct SemanticCountMatch {
    pub pane: u32,
    pub count: u32,
}

/// Check an exact count once. Only a real snapshot can establish zero.
pub fn assert_count_in(
    name: &str,
    window: Option<String>,
    pane: Option<u32>,
    query: &SemanticQuery,
    count: u32,
    timeout: Duration,
) -> Result<SemanticCountMatch> {
    let condition = WaitCondition {
        query,
        expected: WaitFor::Count(count),
    };
    match condition.assert_with(timeout, || semantic_probe_in(name, window, pane, timeout))? {
        WaitReceipt::Count(receipt) => Ok(receipt),
        WaitReceipt::State(_) => unreachable!("count assertions only produce counts"),
    }
}

/// Wait for an exact number of matches without polling. Dropping the future cancels the watch.
pub async fn wait_count_in(
    name: &str,
    window: Option<String>,
    pane: Option<u32>,
    query: &SemanticQuery,
    count: u32,
    timeout: Duration,
) -> Result<SemanticCountMatch> {
    let condition = WaitCondition {
        query,
        expected: WaitFor::Count(count),
    };
    match wait_for(name, window, pane, condition, timeout).await? {
        WaitReceipt::Count(receipt) => Ok(receipt),
        WaitReceipt::State(_) => unreachable!("count waits only produce counts"),
    }
}

/// Read the current matches once. No connected provider is an error, not an empty list.
pub fn query_semantic_in(
    name: &str,
    window: Option<String>,
    pane: Option<u32>,
    query: &SemanticQuery,
    count_only: bool,
    timeout: Duration,
) -> Result<SemanticCollection> {
    read(query, count_only, timeout, || {
        semantic_probe_in(name, window, pane, timeout)
    })
}

pub(crate) fn query_embedded(
    session: &mut Session,
    query: &SemanticQuery,
    count_only: bool,
    timeout: Duration,
) -> Result<SemanticCollection> {
    read(query, count_only, timeout, || {
        session.semantic_probe(0, timeout)
    })
}

fn read(
    query: &SemanticQuery,
    count_only: bool,
    timeout: Duration,
    probe: impl FnOnce() -> Result<SemanticProbe>,
) -> Result<SemanticCollection> {
    validate_read_timeout(timeout)?;
    query.validate()?;
    let deadline = Instant::now() + timeout;
    let probe = probe()?;
    let snapshot = probe
        .snapshot
        .as_ref()
        .context("no connected semantic provider")?;
    let (result, _) = collect(query, count_only, probe.pane, snapshot)?;
    ensure!(Instant::now() < deadline, "semantic query deadline expired");
    Ok(result)
}

pub(super) fn collect(
    query: &SemanticQuery,
    count_only: bool,
    pane: u32,
    snapshot: &Value,
) -> Result<(SemanticCollection, MatchTrace)> {
    let values = nodes(snapshot)?;
    match query {
        SemanticQuery::Control(id) => {
            let matches = Node::by_id(values, id)?.into_iter();
            Ok((collection(pane, count_only, matches), MatchTrace::default()))
        }
        SemanticQuery::Selector(selector) => {
            let (matches, trace) = selector.matches(values)?;
            Ok((collection(pane, count_only, matches), trace))
        }
    }
}

fn collection<'a>(
    pane: u32,
    count_only: bool,
    matches: impl ExactSizeIterator<Item = Node<'a>>,
) -> SemanticCollection {
    let count = matches.len();
    let items = (!count_only).then(|| {
        matches
            .map(|node| SemanticItem {
                control: node.id.to_owned(),
                element: node.element,
                disabled: node.disabled,
                focused: node.focused,
            })
            .collect()
    });
    SemanticCollection { pane, count, items }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn indexes_follow_array_order_even_when_parents_come_later() {
        let snapshot = json!({"format":"terma-semantic-snapshot-v1", "nodes":[
            {"id":"b","parent":"two","role":"button","label":"PRIVATE","element":2,"focused":false,"disabled":true},
            {"id":"a","parent":"one","role":"button","label":"PRIVATE","element":1,"focused":true,"disabled":false},
            {"id":"one","role":"row","element":3,"focused":false,"disabled":false},
            {"id":"two","role":"row","element":4,"focused":false,"disabled":false},
            {"id":"c","parent":"two","role":"button","label":"PRIVATE","element":5,"focused":false,"disabled":false}
        ]});
        let run = |selector, count_only| {
            let query = SemanticQuery::Selector(serde_json::from_value(selector).unwrap());
            collect(&query, count_only, 7, &snapshot)
                .map(|(result, _)| serde_json::to_value(result).unwrap())
        };
        let all = run(json!({"role":"button"}), false).unwrap();
        assert_eq!(
            all,
            json!({"pane":7,"count":3,"items":[
                {"control":"b","element":2,"disabled":true,"focused":false},
                {"control":"a","element":1,"disabled":false,"focused":true},
                {"control":"c","element":5,"disabled":false,"focused":false}
            ]})
        );
        let mut scoped = json!({"name":"PRIVATE","within":[{"role":"row","index":1}]});
        assert_eq!(
            run(scoped.clone(), true).unwrap(),
            json!({"pane":7,"count":2})
        );
        scoped["index"] = json!(1);
        assert_eq!(
            run(scoped.clone(), false).unwrap()["items"][0]["control"],
            "c"
        );
        scoped["index"] = json!(u32::MAX);
        assert_eq!(
            run(scoped, false).unwrap(),
            json!({"pane":7,"count":0,"items":[]})
        );
        let error = run(
            json!({"role":"button","index":0,"within":[{"role":"row"}]}),
            true,
        )
        .unwrap_err();
        assert!(error.to_string().contains("ambiguous semantic scope"));
    }

    #[test]
    fn relative_scopes_resolve_inside_each_row_before_filtering_and_positioning() {
        let tree = json!({"format":"terma-semantic-snapshot-v1","nodes":[
            {"id":"edit","role":"button","parent":"a2","element":8,"focused":false,"disabled":false},
            {"id":"a1","role":"cell","parent":"a","element":3,"focused":false,"disabled":false},
            {"id":"b","role":"row","element":2,"focused":false,"disabled":false},
            {"id":"a","role":"row","element":1,"focused":false,"disabled":false},
            {"id":"b1","role":"cell","parent":"b","element":5,"focused":false,"disabled":false},
            {"id":"a2","role":"cell","parent":"a","element":4,"focused":false,"disabled":false},
            {"id":"other","role":"button","parent":"b1","element":9,"focused":false,"disabled":false}
        ]});
        let run = |selector| {
            let query: SemanticQuery =
                serde_json::from_value(json!({"selector":selector})).unwrap();
            query.validate()?;
            Ok::<_, anyhow::Error>(
                collect(&query, false, 0, &tree)?
                    .0
                    .items
                    .unwrap()
                    .into_iter()
                    .map(|item| item.control)
                    .collect::<Vec<_>>(),
            )
        };
        let mut selector = json!({"role":"row","has":{"role":"button","within":[{"role":"cell"}]}});
        assert!(
            run(selector.clone())
                .unwrap_err()
                .to_string()
                .contains("ambiguous semantic scope")
        );
        selector["has"]["within"][0]["last"] = json!(true);
        assert_eq!(run(selector.clone()).unwrap(), ["b", "a"]);
        selector["has"]["within"][0] = json!({"role":"cell","index":1});
        assert_eq!(run(selector).unwrap(), ["a"]);
        assert_eq!(
            run(json!({"role":"row","hasNot":{"control":"edit"},"last":true})).unwrap(),
            ["b"]
        );
        assert_eq!(
            run(json!({"role":"row","has":{"role":"cell","has":{"control":"edit"}}})).unwrap(),
            ["a"]
        );
        assert!(
            run(json!({"role":"row","has":{"role":"row"}}))
                .unwrap()
                .is_empty()
        );
    }
}
