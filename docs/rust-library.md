# Rust Library

The crate exposes the shot engine, live sessions, and artifact model to Rust callers. The CLI is built on the same `terma::shot`, `terma::session`, `terma::frame`, `terma::render`, and `terma::recording` modules.

Use the `reyamira-terma` package from a [Terma source checkout](install.md#install-the-cli).
For example, if the checkout is beside your Rust project, add this dependency to your `Cargo.toml`:

```toml
[dependencies]
terma = { package = "reyamira-terma", path = "../terma" }
```

After publication, replace `path = "../terma"` with `version = "0.7"` to use the registry package.
Import `terma` in Rust. The package named `terma` on crates.io is a different project.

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
CLI commands and MCP tools share named-session operations; they do not share transport handles, streaming, cancellation, or task management.
The [code map](../CONTRIBUTING.md#code-map) identifies the shared operation modules and MCP adapters.

For a [JSON Lines driver](driver-protocol.md), call `terma::driver::serve(reader, writer)`.
On Unix, use a `BufReader` over a file descriptor, a byte slice, or a `Cursor` as `driver::DriverInput`.
The driver interrupts idle reads if the response stream fails. The writer must implement `Write + Send`.
Use `std::io::BufWriter::new(std::io::stdout())` instead of a thread-local stdout lock.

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

## Semantic Conditions

`terma::session::conditions` checks named sessions and workspaces without input or actions.
It exposes these functions:

```rust
pub async fn wait_semantic_in(
    name: &str,
    window: Option<String>,
    pane: Option<u32>,
    state: SemanticState,
    control: &str,
    element: Option<u64>,
    timeout: Duration,
) -> anyhow::Result<SemanticMatch>;

pub fn assert_semantic_in(
    name: &str,
    window: Option<String>,
    pane: Option<u32>,
    state: SemanticState,
    control: &str,
    element: Option<u64>,
    timeout: Duration,
) -> anyhow::Result<SemanticMatch>;
```

For example, wait for an enabled control, then check application focus once:

```rust
use std::time::Duration;
use terma::session::conditions::{SemanticState, assert_semantic_in, wait_semantic_in};

let matched = wait_semantic_in(
    "app", None, None, SemanticState::Enabled, "submit", None, Duration::from_secs(5),
).await?;
let focused = assert_semantic_in(
    "app", None, Some(matched.pane), SemanticState::Focused, "editor", None, Duration::from_secs(1),
)?;
```

`SemanticState` variants are `Available`, `Absent`, `Enabled`, `Disabled`, `Focused`, and `Unfocused`.
They serialize as lowercase names.
`Available` includes disabled controls. All variants except `Absent` require a present control.
`Absent` requires a real provider snapshot without the ID, not the unavailable-provider empty fallback.
`SemanticState` implements `clap::ValueEnum`, `Serialize`, `Deserialize`, `JsonSchema`, `Clone`, `Copy`, `Debug`, `Eq`, and `PartialEq`.

`control` contains an exact snapshot node ID of 1–256 UTF-8 bytes.
`Some(element)` requires that live element and rejects replacements with the same ID.
Elements must be nonnegative JavaScript safe integers; `Absent` forbids an element guard.
`SemanticMatch` contains `control: String`, `state: SemanticState`, `pane: u32`, and `element: Option<u64>`.
An absent match omits `element` when serialized.

Choose either `window` or `pane`; omit both to resolve the current active pane.
The operation binds that pane once and follows its stable ID across moves.
Later workspace selection changes do not retarget it. Direct sessions use pane 0.
Neither function changes workspace selection.

Both functions require the OpenTUI host and `semantic.snapshot`.
A snapshot-only provider can satisfy the initial check.
`wait_semantic_in` checks initially, subscribes, and checks again before waiting.
Later changes require `semantic.events`; a late provider can establish state through a baseline event.
Fresh snapshots follow semantic changes only, without polling.
`assert_semantic_in` performs one bounded check and fails if the condition is false.
Durations must be 1–30000 ms and cover the complete operation.
Timeouts, provider errors, target loss, and subscription loss return errors without labels or snapshot contents.
State and count diagnostics report expected and observed results, with pane and selection details when available.
Selection details identify the target or failed 1-based scope and count candidates through applicable selection stages.
Wait errors use the last observation, without another snapshot read.
New diagnostics omit label, role, and ID values, selector inputs, provider text, and raw snapshots.
See [failure diagnostics](semantic-protocol.md#failure-diagnostics) for narrowing guidance and privacy limits.

CLI examples are `terma wait-semantic app enabled submit` and `terma assert-semantic app focused editor`.
The CLI defaults are 5000 ms (`--timeout`) and 1000 ms (`--deadline-ms`), respectively.
MCP exposes `wait_semantic` and `assert_semantic` with `control` or `selector` and the same defaults.
Existing text waits and the public event schema stay unchanged.

## Semantic discovery

Use `SemanticQuery::Control(id)` for a known ID or `SemanticQuery::Selector` to search the current snapshot.
Selectors compare `role` and `name` exactly against the node's `role` and `label`.
Each scope must identify one ancestor before the next search can start.
Ambiguity is an error, even if only one candidate is enabled or matches an element guard.

```rust
use std::time::Duration;
use terma::session::SemanticAction;
use terma::session::conditions::{
    SemanticQuery, SemanticScope, SemanticSelector, SemanticState, action_query_in, wait_query_in,
};

let save = SemanticQuery::Selector(SemanticSelector {
    role: Some("button".into()),
    name: Some("Save Changes".into()),
    within: vec![SemanticScope { control: Some("account".into()), ..Default::default() }],
    ..Default::default()
});
let ready = wait_query_in(
    "app", None, None, SemanticState::Enabled, &save, None, Duration::from_secs(5),
).await?;
action_query_in(
    "app", None, Some(ready.pane), SemanticAction::Activate, &save, ready.element, Duration::from_secs(1),
)?;
```

`assert_query_in` takes the same arguments as `wait_query_in` and checks once, synchronously.
Both return `QueryMatch`. Only an absent selector match lacks a `control` ID.
Selector actions require daemon protocol v16, v17 for indexes, and v18 for `last`, `has`, or `has_not` on any step.
The daemon resolves the selector and dispatches one ID-based action with the observed element guard on the same provider connection.
The guard protects against replacement, not a label change on the same element after resolution.

## Semantic collections

`query_semantic_in` reads one fresh snapshot from a named session or workspace (daemon v15 or newer).
It returns `SemanticCollection { pane, count, items }`. Pass `true` for `count_only` to omit the items.
No matches produce zero and an empty list. A missing provider returns an error instead.

```rust
use std::time::Duration;
use terma::session::conditions::{SemanticQuery, SemanticSelector, query_semantic_in};

let rows = SemanticQuery::Selector(SemanticSelector {
    role: Some("row".into()),
    ..Default::default()
});
let rows = query_semantic_in("app", None, None, &rows, false, Duration::from_secs(1))?;
for item in rows.items.unwrap() {
    println!("{}: element {}, disabled={}, focused={}", item.control, item.element, item.disabled, item.focused);
}
```

Use `index: Some(1)` on a selector or role/name scope to choose the second match in the provider's node array.
Terma filters by scope and identity before indexing. It checks state and element guards afterward.
An out-of-range index matches nothing. An unindexed scope must still resolve uniquely.
Positions can change between calls. To target the same item later, use its `control` with `Some(item.element)` in the returned pane.

Use `has` to require a strict descendant and `has_not` to exclude one.
For example, select the last row that contains a control named “Personal Account”:

```rust
use terma::session::conditions::{SemanticQuery, SemanticRelative, SemanticSelector};

let account = SemanticQuery::Selector(SemanticSelector {
    role: Some("row".into()),
    has: Some(Box::new(SemanticRelative::Selector(SemanticSelector {
        name: Some("Personal Account".into()),
        ..Default::default()
    }))),
    last: true,
    ..Default::default()
});
```

`name` on the outer selector tests the row's own accessible name.
Each relative selector starts inside that row. Multiple matching descendants satisfy `has`.
Use `SemanticRelative::Control { control }` for an exact descendant ID.
Use `index: Some(0)` for first. Do not combine `last: true` with an index.
Each selector allows eight scopes. A query allows eight nested descendant filters and 32 total steps.

Use `wait_count_in` for an exact collection size, or `assert_count_in` to check it once.
Both take a `u32` count and return `SemanticCountMatch { pane, count }`.

```rust
use std::time::Duration;
use terma::session::conditions::{SemanticQuery, SemanticSelector, assert_count_in, wait_count_in};

let rows = SemanticQuery::Selector(SemanticSelector {
    role: Some("row".into()),
    ..Default::default()
});
let ready = wait_count_in("app", None, None, &rows, 3, Duration::from_secs(5)).await?;
assert_count_in("app", None, Some(ready.pane), &rows, 3, Duration::from_secs(1))?;
```

The wait checks the current snapshot, subscribes to semantic events, then checks again to cover changes during registration.
After that, only a semantic change triggers a new snapshot. Dropping the future cancels the subscription.
A snapshot-only provider can satisfy the first check. A disconnected provider cannot confirm zero matches.
Counts include disabled matches. An indexed selector or an exact ID matches at most one control.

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
[complete MCP example](mcp.md#native-mcp-events).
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
