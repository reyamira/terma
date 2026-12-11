//! Live change notifications for named sessions and workspaces. No terminal bytes are retained.

use anyhow::{Result, bail};
use rmcp::schemars;
use serde::{Deserialize, Serialize};

#[cfg(unix)]
mod hub;
#[cfg(unix)]
pub(crate) use hub::{Hub, Layout, Source, Window};

/// A notification describes activity, not the contents of a terminal frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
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
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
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

/// Changes are coalesced per daemon turn. Sequence numbers are local to one subscription.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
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
