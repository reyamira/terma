//! Live change notifications for named sessions and workspaces. No terminal bytes are retained.

use anyhow::{Result, bail};
use rmcp::schemars;
use serde::{Deserialize, Serialize};

#[cfg(unix)]
mod hub;
#[cfg(unix)]
pub(crate) use hub::{Hub, Layout, Source, Window};

/// A notification describes activity, not the contents of a terminal frame.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS,
)]
#[serde(rename_all = "lowercase")]
pub enum EventKind {
    Ready,
    Output,
    Bell,
    Semantic,
    Resize,
    Layout,
    Exit,
    Removed,
    Closed,
}

/// Provider-reported changes. Never includes application text, node IDs, or labels.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
    ts_rs::TS,
    clap::ValueEnum,
)]
#[serde(rename_all = "lowercase")]
#[value(rename_all = "lowercase")]
pub enum SemanticChange {
    Baseline,
    Added,
    Removed,
    Focused,
    Blurred,
    Enabled,
    Disabled,
    Updated,
    Completed,
    Opened,
}

/// Select exact provider change kinds and, optionally, one semantic node.
#[derive(Default, Debug, Deserialize, Serialize, Clone)]
pub struct SemanticFilter {
    #[serde(default)]
    pub changes: Vec<SemanticChange>,
    pub control: Option<String>,
}

impl SemanticFilter {
    pub(crate) fn validate(&self) -> Result<()> {
        anyhow::ensure!(
            self.changes.len() <= 10,
            "semantic filters accept at most 10 change kinds"
        );
        for (index, change) in self.changes.iter().enumerate() {
            anyhow::ensure!(
                !self.changes[..index].contains(change),
                "semantic filter change kinds must be unique"
            );
        }
        if let Some(control) = &self.control {
            anyhow::ensure!(
                !control.is_empty() && control.len() <= 256,
                "semantic control must contain 1 to 256 UTF-8 bytes"
            );
            anyhow::ensure!(
                !self.changes.contains(&SemanticChange::Baseline),
                "baseline cannot be filtered by semantic control"
            );
        }
        Ok(())
    }

    fn request(self, window: Option<String>, pane: Option<u32>) -> Result<super::Request> {
        self.validate()?;
        Ok(if self.changes.is_empty() && self.control.is_none() {
            super::Request::SubscribeSemantic { window, pane }
        } else {
            super::Request::SubscribeSemanticFiltered {
                window,
                pane,
                filter: self,
            }
        })
    }
}

/// Changes are coalesced per daemon turn. Sequence numbers are local to one subscription.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
pub struct Event {
    pub seq: u64,
    pub kind: EventKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pane: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cols: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rows: Option<u16>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<SemanticChange>,
}

/// Drop the subscription to stop receiving notifications without stopping the session.
pub struct Subscription {
    #[cfg(unix)]
    lines: tokio::io::Lines<tokio::io::BufReader<tokio::net::UnixStream>>,
}

impl Subscription {
    #[cfg(all(test, unix))]
    pub(crate) fn from_test_stream(stream: tokio::net::UnixStream) -> Self {
        use tokio::io::AsyncBufReadExt;
        Self {
            lines: tokio::io::BufReader::new(stream).lines(),
        }
    }

    /// Wait for a change. Cancelling this future does not consume a partial event.
    /// Stop reading after `Closed`. Unexpected disconnection requires a fresh subscription.
    #[cfg(unix)]
    pub async fn next_event(&mut self) -> Result<Event> {
        use anyhow::Context;
        while let Some(line) = self.lines.next_line().await? {
            if !line.is_empty() {
                return serde_json::from_str(&line).context("invalid session event");
            }
        }
        bail!("event stream disconnected; subscribe again and refresh terminal state")
    }

    #[cfg(not(unix))]
    pub async fn next_event(&mut self) -> Result<Event> {
        bail!("named session events require macOS or Linux")
    }
}

/// Subscribe to all panes, a named window (following renames), or a stable pane ID.
/// The ready event is the boundary for future changes, not a replay of past activity.
pub async fn subscribe(
    name: &str,
    window: Option<String>,
    pane: Option<u32>,
) -> Result<(Subscription, Event)> {
    connect(name, super::Request::Subscribe { window, pane }).await
}

/// Watch provider changes and target lifecycle events, without subscribing to PTY activity.
pub async fn subscribe_semantic(
    name: &str,
    window: Option<String>,
    pane: Option<u32>,
) -> Result<(Subscription, Event)> {
    connect(name, super::Request::SubscribeSemantic { window, pane }).await
}

/// Watch matching provider changes and all target lifecycle events.
/// Empty change kinds match all kinds. A control matches only that exact semantic node ID.
pub async fn subscribe_semantic_filtered(
    name: &str,
    window: Option<String>,
    pane: Option<u32>,
    filter: SemanticFilter,
) -> Result<(Subscription, Event)> {
    connect(name, filter.request(window, pane)?).await
}

#[cfg(unix)]
async fn connect(name: &str, request: super::Request) -> Result<(Subscription, Event)> {
    use anyhow::{Context, ensure};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    super::validate_name(name)?;
    let path = super::socket_path(name)?;
    let mut stream = tokio::net::UnixStream::connect(&path)
        .await
        .with_context(|| format!("connect to session at {}; is it running?", path.display()))?;
    stream.write_all(&serde_json::to_vec(&request)?).await?;
    stream.shutdown().await?;
    let mut lines = BufReader::new(stream).lines();
    let first = tokio::time::timeout(std::time::Duration::from_secs(5), lines.next_line())
        .await
        .context("timed out waiting for event subscription")??
        .context("session disconnected before subscription was ready")?;
    // Older daemons reject the new request with a normal, EOF-delimited control response.
    let ready: Event = match serde_json::from_str(&first) {
        Ok(event) => event,
        Err(error) => {
            if let Ok(response) = serde_json::from_str::<super::Response>(&first) {
                if let Some(capability) = request.requirements().capability {
                    capability.require(&response)?;
                }
                if let Some(message) = response.error {
                    bail!(message);
                }
            }
            return Err(error).context("invalid subscription response");
        }
    };
    ensure!(
        ready.kind == EventKind::Ready && ready.seq == 0,
        "expected subscription ready event"
    );
    Ok((Subscription { lines }, ready))
}

#[cfg(not(unix))]
async fn connect(_: &str, _: super::Request) -> Result<(Subscription, Event)> {
    bail!("named session events require macOS or Linux")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn cancelling_an_event_read_preserves_its_partial_line() {
        use std::future::{Future, poll_fn};
        use std::task::Poll;
        use tokio::io::AsyncWriteExt;

        let (reader, mut writer) = tokio::net::UnixStream::pair().unwrap();
        let mut subscription = Subscription::from_test_stream(reader);
        writer
            .write_all(b"\n{\"seq\":1,\"kind\":\"semantic\",\"pane\":3,\"changes\":[\"up")
            .await
            .unwrap();
        tokio::time::timeout(
            std::time::Duration::from_secs(1),
            subscription.lines.get_ref().get_ref().readable(),
        )
        .await
        .unwrap()
        .unwrap();
        let mut pending = Box::pin(subscription.next_event());
        poll_fn(|cx| {
            assert!(pending.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
        drop(pending);

        writer.write_all(b"dated\"]}\n").await.unwrap();
        let event =
            tokio::time::timeout(std::time::Duration::from_secs(1), subscription.next_event())
                .await
                .unwrap()
                .unwrap();
        assert_eq!(
            (event.seq, event.kind, event.pane),
            (1, EventKind::Semantic, Some(3))
        );
        assert_eq!(event.changes, [SemanticChange::Updated]);

        writer.shutdown().await.unwrap();
        let error =
            tokio::time::timeout(std::time::Duration::from_secs(1), subscription.next_event())
                .await
                .unwrap()
                .unwrap_err();
        assert!(error.to_string().contains("subscribe again and refresh"));
    }

    #[test]
    fn semantic_selectors_validate_exact_values_and_utf8_byte_limits() {
        let filter = |changes, control| SemanticFilter { changes, control };
        assert!(filter(Vec::new(), None).validate().is_ok());
        assert!(
            filter(vec![SemanticChange::Baseline], None)
                .validate()
                .is_ok()
        );
        assert!(
            filter(vec![SemanticChange::Updated, SemanticChange::Updated], None,)
                .validate()
                .is_err()
        );
        assert!(
            filter(vec![SemanticChange::Updated; 11], None)
                .validate()
                .is_err()
        );
        for control in ["", &"é".repeat(129)] {
            assert!(filter(Vec::new(), Some(control.into())).validate().is_err());
        }
        assert!(filter(Vec::new(), Some("é".repeat(128))).validate().is_ok());
        assert!(
            filter(vec![SemanticChange::Baseline], Some("save".into()))
                .validate()
                .is_err()
        );
        assert!(
            filter(vec![SemanticChange::Updated], Some(" Save ".into()))
                .validate()
                .is_ok()
        );
    }

    #[test]
    fn default_filters_keep_the_old_request_and_selectors_use_a_distinct_request() {
        let default: SemanticFilter = serde_json::from_str("{}").unwrap();
        assert!(matches!(
            default.request(None, None).unwrap(),
            super::super::Request::SubscribeSemantic { .. }
        ));
        let filtered = SemanticFilter {
            changes: vec![SemanticChange::Updated],
            control: None,
        };
        let request = filtered.request(None, Some(3)).unwrap();
        let value = serde_json::to_value(&request).unwrap();
        assert!(value.get("SubscribeSemanticFiltered").is_some());
        assert!(matches!(
            request.requirements().capability,
            Some(super::super::ProtocolCapability::SemanticFilters)
        ));
    }
}
