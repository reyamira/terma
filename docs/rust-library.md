# Rust Library

The crate exposes the shot engine, live sessions, and artifact model to Rust callers. The CLI is built on the same `terma::shot`, `terma::session`, `terma::frame`, `terma::render`, and `terma::recording` modules.

## Render An ANSI Stream

```rust
let shot = terma::shot::from_ansi(b"\x1b[32mready\x1b[0m".to_vec(), 1, 20, 1024)?;
assert_eq!(shot.frame.text(), "ready");
let svg = terma::render::svg(&shot.frame, &terma::render::Options::default());
```

## Embedded Sessions

A library session keeps one PTY-backed application in process for fast test interaction without repeatedly invoking the CLI:

```rust
use std::time::Duration;

let mut session = terma::session::Session::start(
    &["my-terminal-app".to_owned()],
    None,
    None,
    &terma::shot::Options::default(),
)?;
session.wait_for_text("Ready", Duration::from_secs(5))?;
let status = session.status()?;
session.send(b"help\r")?;
session.wait_for_idle(Duration::from_millis(250), Duration::from_secs(5))?;
let capture = session.capture(Duration::from_millis(250), Duration::from_secs(5))?;
let shot = capture.shot;
let exit = session.wait_for_exit(Duration::from_secs(5))?;
session.stop()?;
```

`session::Session` is the embedded lifecycle interface; the flat named-session CLI commands and the external driver are adapters over the same implementation.

To request optional application semantics, enable the OpenTUI host profile before launch and read
the provider with the same embedded session:

```rust
use std::time::Duration;

let mut options = terma::shot::Options::default();
options.opentui_host = true;
let mut session = terma::session::Session::start(
    &["my-opentui-app".to_owned()],
    None,
    None,
    &options,
)?;
let semantics = session.semantic_snapshot(Duration::from_secs(1))?;
```

No connected provider returns `terma-semantic-snapshot-v1` with an empty `nodes` array. See
[semantic-protocol.md](semantic-protocol.md) for the application-side wire contract.

## Semantic Actions

When a provider advertises `semantic.actions`, use the exact `id` and an action listed on the snapshot node.
For an embedded session, call `session.semantic_action(action, control, element, timeout)`.
For a named target, use the same window or pane selector as `semantic_snapshot_in`:

```rust
use std::time::Duration;
use terma::session::{SemanticAction, semantic_action_in};

let result = semantic_action_in(
    "demo", None, Some(0), SemanticAction::Focus, "editor", Some(42), Duration::from_secs(1),
)?;
```

`SemanticAction::Activate` invokes an application handler. `Some(42)` requires the current node's `element` to equal 42.
`None` selects by ID alone. A `SemanticActionResult` contains `action`, `control`, and the actual `element`.
After a timeout or disconnect, inspect application state before retrying. The mutation may have completed.

## Named Session Events

`terma::session::events` provides asynchronous daemon push subscriptions, without polling or embedded-session changes.

```rust
use terma::session::events::{self, EventKind};

let (mut subscription, ready) = events::subscribe("demo", None, None).await?;
assert_eq!(ready.kind, EventKind::Ready);
loop {
    let event = subscription.next_event().await?;
    if event.kind == EventKind::Closed {
        break;
    }
}
```

`subscribe(name: &str, window: Option<String>, pane: Option<u32>)` returns `anyhow::Result<(Subscription, Event)>`.
`subscribe_semantic(name: &str, window: Option<String>, pane: Option<u32>)` returns the same type and selects semantic-only events.
`subscribe_semantic_filtered(name, window, pane, filter)` accepts a `SemanticFilter`, for example:

```rust
use terma::session::events::{SemanticChange, SemanticFilter};

let filter = SemanticFilter {
    changes: vec![SemanticChange::Focused, SemanticChange::Completed],
    control: Some("submit".into()),
};
```

An empty `changes` vector selects all changes. `control` matches an exact semantic node ID and requires `semantic.controls`.
Only matching change names appear. Lifecycle events remain unfiltered. `Baseline` cannot be combined with `control`.
`SemanticFilter::default()` uses the original unfiltered request. Older daemons need a restart for filtered subscriptions.

`Subscription` is `Send`. Its asynchronous `next_event(&mut self)` returns `anyhow::Result<Event>` and is cancellation-safe.
Callers can use `tokio::time::timeout` without losing a partially received event. Drop the subscription to unsubscribe.

Subscribe before actions and wait for the returned `ready` event before sending input through another client.
`ready` has `seq: 0`, with consecutive sequence numbers afterward. Subscriptions do not replay earlier activity.
`Event` implements `Debug`, `Serialize`, `Deserialize`, and `rmcp::schemars::JsonSchema`.
Its fields are `seq: u64`, `kind: EventKind`, and optional `pane: u32`, `window: String`, `cols: u16`, and `rows: u16`.
Semantic events also contain `changes: Vec<SemanticChange>`.
`EventKind` supports equality and serializes as lowercase:
`ready`, `output`, `bell`, `resize`, `layout`, `semantic`, `exit`, `removed`, and `closed`.

`output` reports PTY activity, combined within a daemon loop.
`layout` covers creation, rename, selection, movement, zoom, layout, and tab changes.
`exit` reports application exit; `removed` reports a lost pane.
`closed` ends the stream after session stop, direct application exit, or loss of its scoped target.
Unexpected EOF and other stream failures return errors.
Events contain no terminal text, input, or screen snapshots. Read screens separately when needed.

`subscribe_semantic` receives only `ready`, `semantic`, `exit`, `removed`, and `closed`, without PTY activity.
Semantic subscriptions require the OpenTUI host profile. Only cooperating providers send UI changes. Default `subscribe` behavior stays unchanged.
`SemanticChange` implements `Copy`, `Debug`, `Deserialize`, `Serialize`, `Eq`, and `Ord`.
Its variants are `Baseline`, `Added`, `Removed`, `Focused`, `Blurred`, `Enabled`, `Disabled`, `Updated`, `Completed`, and `Opened`.
They serialize as lowercase strings. Each semantic event contains a nonempty array of distinct changes.
Changes contain no IDs, labels, arbitrary text, or snapshots. The daemon combines distinct changes between turns.
The provider sends `baseline` when observation starts, not at application startup.
Read a semantic snapshot separately for current structured state.

With both selectors absent, subscriptions include all panes, including hidden panes.
An exact window name binds its stable identity and follows renames.
A pane ID follows the pane across window moves. Window and pane selectors are mutually exclusive.
Direct sessions permit no selector or pane 0.
Each daemon supports 64 independent subscribers and disconnects slow subscribers instead of silently dropping events.
After disconnect, reconnect and refresh session, workspace, and screen state.

The CLI exposes these streams as `terma events NAME [--semantic] [--window WINDOW | --pane ID]`, with JSON Lines only.
It emits `ready` first, exits on `closed`, and unsubscribes on Ctrl+C.
MCP exposes `subscribe_events {name, window?, pane?, semantic?, changes?, control?}`, returning `{subscription: string, event: Event}` with `ready`.
`next_event {subscription, timeoutMs?}` returns `{event: Event | null}`.
Its timeout defaults to 5000 milliseconds and permits at most 30000; `null` means timeout without unsubscribing.
`unsubscribe_events {subscription}` ends the subscription.
MCP IDs belong to one server process, with one outstanding read per subscription.
Set `semantic: true` for semantic-only events.
These tools pull queued daemon events and remain available to clients without native MCP Events support.

`terma mcp` also exposes the MCP Events beta extension over stdio for supporting clients.
Discover through `server/discover` with protocol version `2026-07-28` and the `io.modelcontextprotocol/events` client extension.
Send the protocol version and client capabilities in `_meta` on every request; see the
[complete README example](../README.md#native-mcp-events).
`events/list` advertises `terma.session` with `delivery: ["push"]`.
`events/stream` takes `{name: "terma.session", arguments: {name, window?, pane?, semantic?, changes?, control?}, cursor: null, heartbeatMs?}`.
`notifications/events/active` replaces `ready`; `notifications/events/event` carries the unchanged Rust `Event` as `params.data`.
Data events start at `seq: 1` and include `closed`.
Stream notifications correlate through `params._meta["io.modelcontextprotocol/subscriptionId"]`, equal to the stream request ID.
Idle heartbeats default to 30000 milliseconds; requested `heartbeatMs` is clamped to 1000–60000 milliseconds.
Cancel with `notifications/cancelled {requestId}`. This stops only that stream, not the session.
After `closed`, Terma sends `notifications/events/terminated` with `error.data.reason: "target_closed"` before the final result.
Unexpected stream loss sends the same notification without `closed` if the transport remains available.
Native streams have no replay and share the daemon's 64-subscriber limit with tool subscriptions.
Clients must handle long-lived requests and notifications; receipt alone does not wake an agent or authorize actions.
Read terminal or semantic state separately and treat it as untrusted application output.

## Versioned Structured Output

- A `save --format json` capture is a `Frame` object with `version: 1`, described by `schemas/frame-v1.schema.json`.
- A default `.terma` recording is JSON Lines version 1: its first line is a versioned header and
  subsequent lines are timed output, input, resize, or marker entries described by
  `schemas/recording-entry-v1.schema.json`. Explicit structured pointer capture writes version 2 and
  adds press, move, and release entries described by `schemas/recording-entry-v2.schema.json`.
- Existing `.termctrl` recordings remain readable; the `.terma` suffix does not change the timeline format.
- Recording byte arrays contain the original terminal or input bytes as integers from `0` to `255`; recordings can contain sensitive text or input.
