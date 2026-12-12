use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    Node, SemanticQuery, Session, WaitCondition, WaitFor, WaitReceipt, nodes, semantic_probe_in,
    validate_read_timeout, wait_for,
};
use crate::session::SemanticProbe;

/// Matches from one provider snapshot, in the order of its node array.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SemanticCollection {
    pub pane: u32,
    pub count: usize,
    /// Omitted for count-only queries, empty for a list with no matches.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<Vec<SemanticItem>>,
}

/// The identity and state of a match, without application labels or content.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SemanticItem {
    pub control: String,
    pub element: u64,
    pub disabled: bool,
    pub focused: bool,
}

/// A successful exact-count condition in one pane.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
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
    let result = query_semantic_in(name, window, pane, query, true, timeout)?;
    result.assert_count(count)
}

impl SemanticCollection {
    pub(crate) fn assert_count(&self, count: u32) -> Result<SemanticCountMatch> {
        if self.count != count as usize {
            return Err(super::SemanticMismatch(format!(
                "semantic assertion failed in pane {}: expected count {count}; observed count {}",
                self.pane, self.count
            ))
            .into());
        }
        Ok(SemanticCountMatch {
            pane: self.pane,
            count,
        })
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
    let result = collect(query, count_only, probe.pane, snapshot)?;
    ensure!(Instant::now() < deadline, "semantic query deadline expired");
    Ok(result)
}

pub(super) fn collect(
    query: &SemanticQuery,
    count_only: bool,
    pane: u32,
    snapshot: &Value,
) -> Result<SemanticCollection> {
    let values = nodes(snapshot)?;
    let mut items = (!count_only).then(Vec::new);
    let mut count = 0;
    let mut add = |node: Node<'_>| {
        count += 1;
        if let Some(items) = &mut items {
            items.push(SemanticItem {
                control: node.id.to_owned(),
                element: node.element,
                disabled: node.disabled,
                focused: node.focused,
            });
        }
    };
    match query {
        SemanticQuery::Control(id) => {
            if let Some(node) = Node::by_id(values, id)? {
                add(node);
            }
        }
        SemanticQuery::Selector(selector) => selector.matches(values)?.for_each(add),
    }
    Ok(SemanticCollection { pane, count, items })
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
                .map(|result| serde_json::to_value(result).unwrap())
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
}
