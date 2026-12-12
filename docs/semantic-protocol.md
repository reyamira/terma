# Application Semantic Protocol

Terma can read structured UI state, subscribe to changes, and request actions from a cooperating application.
The protocol is separate from terminal output and is available only to commands launched with the OpenTUI host profile.

## Transport

Terma creates an owner-only Unix stream socket and passes its absolute path to the child
as `TERMA_SEMANTIC_SOCKET`. The variable is reserved: ordinary and nested launches remove any
inherited value, while each `--host opentui` launch receives a fresh socket.

Messages are UTF-8 JSON followed by `\n`. A message may contain at most 8 MiB. The application must
connect and send its handshake within five seconds of the socket being accepted:

```json
{"type":"hello","protocolVersion":1,"application":{"name":"my-tui","version":"1.0.0"},"capabilities":["semantic.snapshot","semantic.events","semantic.controls"]}
```

`application.name` is required and nonempty. `application.version` is optional. Terma
accepts protocol version 1 and responds:

```json
{"type":"ready","protocolVersion":1}
```

An incompatible or malformed provider is an error. An application that never connects is treated as
having no semantic provider and produces the empty snapshot.
`semantic.events` is optional and additive to protocol version 1. The `ready` message stays unchanged.

## Snapshots

Terma sends at most one request at a time on a provider connection:

```json
{"type":"semantic.snapshot","id":1}
```

The application returns the same safe-integer request ID with either a JSON value:

```json
{"type":"result","id":1,"value":{"format":"terma-semantic-snapshot-v1","nodes":[]}}
```

or an application error:

```json
{"type":"error","id":1,"error":{"code":"NOT_READY","message":"the UI is still mounting"}}
```

`error.code` and `error.message` must be strings. Terma preserves the provider's JSON
value without imposing an application-specific schema. The official OpenTUI adapter emits
`terma-semantic-snapshot-v1`, whose `nodes` contain unique `id`, `role`, optional `label`, numeric
`element`, `focused`, and `disabled` fields. Optional `parent` is the nearest semantic ancestor's ID.
Roots omit `parent`. This additive field does not change snapshot format v1.

`terma show NAME --format semantic` uses `--deadline-ms` as one absolute deadline across the named
session request and application response; the default is 1000 ms and the range is 1–30000 ms. A timeout closes the provider
connection so a late reply cannot be mistaken for a later request. Providers should reconnect after
an established connection closes. The official OpenTUI adapter does this automatically.

## Role And Accessible Name Discovery

Actions, conditions, and collection reads accept exactly one target: the existing `control` string or a `selector` object.
ID-only requests remain unchanged. Collections, positions, and filters add no application socket messages or capabilities; the socket remains version 1.

```json
{"selector":{"role":"button","name":"Save Changes","within":[{"role":"dialog","name":"Profile"},{"control":"form"}]}}
```

A selector accepts `role`, `name`, `index`, `last`, `has`, `hasNot`, and `within`, with role or name required.
Matching is exact and case-sensitive, not substring or regular-expression matching.
`role` compares against node `role`; accessible name compares against node `label`, including its fallback.
All supplied constraints use AND.
Each role, name, and control ID contains 1–256 UTF-8 bytes.
Nulls, unknown fields, and malformed shapes are rejected.

Each selector's `within` contains at most eight scopes, outermost first.
Role/name scopes accept `role`, `name`, `index`, `last`, `has`, and `hasNot`.
Exact-ID scopes use `{control: string}` alone and accept no modifiers.
Each unpositioned scope must resolve uniquely before the next scope searches its strict descendants.
The final target must be a strict descendant of the last scope; a scope never matches itself.
An omitted or empty `within` searches all snapshot nodes.
A missing scope means no matching descendant.

`has` requires one or more matching strict descendants; `hasNot` requires none.
Each value is a `SemanticRelative`: a full selector, including `within`, positions, and nested filters, or `{control: string}` alone.
Relative exact IDs accept no modifiers.
Each relative selector runs inside its candidate in the same snapshot and session, excluding self, siblings, and ancestors.
Inner `within` scopes resolve uniquely inside each candidate unless explicitly positioned.
Multiple matching final descendants satisfy `has`; they are not an ambiguity error.
The full input permits 32 selector steps, including roots, scopes, and relative controls.
Each branch permits eight nested `has`/`hasNot` edges.

Position selection is explicit opt-in.
`index` must be an integer from 0 through 4294967295.
`last: true` selects the final match and cannot accompany `index`; false is equivalent to omission.
Positions follow provider snapshot `nodes` array order, not tree traversal or visual order.
Role/name and descendant filters run before positions, for both targets and scopes.
Disabled, focused, and element checks run after positions; they never choose another node.
A missing scope or out-of-range position means no match.
Ambiguous unpositioned intermediate scopes remain errors, including for collection reads and relative filters.
Unpositioned actions and state conditions reject multiple target matches before state or element filtering.
This also applies to `absent`, disabled targets, and negated assertions.
No operation implicitly selects the first match.
Ambiguity errors do not expose labels or arbitrary provider output.

For example, find the Personal Account row, then activate its Edit button:

```bash
terma query-semantic app --role row --has '{"name":"Personal Account"}' --has-not '{"role":"alert"}'
terma act app activate --selector '{"role":"button","name":"Edit","within":[{"role":"row","has":{"name":"Personal Account"},"hasNot":{"role":"alert"},"index":0}]}'
```

MCP keeps existing tool names and the direct `selector` input.
For example: `{"role":"row","has":{"name":"Personal Account"},"hasNot":{"role":"alert"},"last":true}`.

The OpenTUI adapter can set explicit metadata keyed by renderable ID:

```ts
provideTerma(renderer, {
  application: { name: "my-tui" },
  semantics: {
    profile: { role: "dialog", name: "Profile" },
    save: { role: "button", name: "Save Changes" },
  },
  actions: { activate: { save: saveProfile } },
})
const snapshot = semanticSnapshot(renderer, {
  semantics: { profile: { role: "dialog", name: "Profile" } },
})
```

Metadata supplies semantic role and accessible name without changing visible text.
Visible metadata-tagged containers appear even when they are not interactive.
Parent links follow semantic ancestry, skipping renderables absent from the semantic snapshot.

## Semantic Collections

```bash
terma query-semantic app --role button --label Delete --count-only
terma query-semantic app --role row --index 1
terma query-semantic app --selector '{"name":"Delete","within":[{"role":"row","index":1}]}'
```

`query-semantic NAME [ID]` accepts the same ID, role/label, `--within ID`, and JSON selector syntax as actions and conditions.
Each read takes one immediate fresh snapshot, without watching, polling, or actions.
Unpositioned final selectors return all matching nodes in snapshot array order.
ID and positioned targets return zero or one item.
Missing scopes and out-of-range positions produce empty results; a missing provider is an error, never zero.

The JSON reply contains `{pane: number, count: number, items?: SemanticItem[]}`.
Each item is `{control: string, element: number, disabled: boolean, focused: boolean}`, without labels.
`--count-only` omits `items`; otherwise it includes `items`, even as `[]`.
`--deadline-ms` defaults to 1000 ms and accepts 1–30000 ms for the complete read.
Use `--window NAME` or `--pane ID`, not both; omission targets the current active pane.
Reads do not change workspace selection. Direct sessions use pane 0.

MCP `query_semantic` accepts `{name, control?, selector?, countOnly?, deadlineMs?, window?, pane?}`.
Supply exactly one of `control: string` or a direct `selector` object.
`countOnly` is an optional boolean, defaulting to false.
The driver exposes the same read as `querySemantic` without name, window, or pane parameters.
Named reads require daemon v15; selectors using `last`, `has`, or `hasNot` on any target or scope require v18.

With role/label shorthand on semantic commands, use one of `--index N`, `--first`, or `--last`.
`--has JSON` and `--has-not JSON` each take one `SemanticRelative` object with role/label shorthand.
Do not combine shorthand flags with an ID or `--selector`; use JSON for complex scopes.

### Exact-Count Checks

```bash
terma wait-count app 3 --role row
terma assert-count app 0 --role dialog --label "Profile"
```

`wait-count NAME COUNT [ID]` and `assert-count NAME COUNT [ID]` reuse all query target and pane/window options.
`COUNT` is an integer from 0 through 4294967295.
They count every match, including disabled controls; no state, element, or count-only option applies.
Unpositioned final selectors can match many controls; intermediate scopes must still resolve uniquely.
Success contains only `{pane: number, count: number}`, without items or labels.

Assertions take one immediate fresh snapshot.
Waits check, register the shared semantic watch, and recheck to avoid races.
Later semantic changes trigger fresh snapshots, without polling.
A snapshot-only provider can satisfy the initial check; pending waits require `semantic.events`.
The check stays bound to its initially resolved pane, even after selection changes or pane moves.
A missing or disconnected provider cannot prove zero; an actual empty snapshot can.

`wait-count` uses `--timeout` (5000 ms); `assert-count` uses `--deadline-ms` (1000 ms).
Both accept 1–30000 ms for the complete operation.
Timeout errors report the expected and last observed count. See [failure diagnostics](#failure-diagnostics) for selection details and privacy limits.

| MCP tool | Arguments |
| --- | --- |
| `wait_semantic_count` | `{name, count, control?, selector?, timeoutMs?, window?, pane?}` |
| `assert_semantic_count` | `{name, count, control?, selector?, deadlineMs?, window?, pane?}` |

Supply exactly one of `control` or a direct `selector` object.
These checks reuse daemon v15 probes and subscriptions; they add no provider messages or capabilities.
Driver methods are `waitSemanticCount` and `assertSemanticCount`, without name, window, or pane parameters.
Only a genuine immediate assertion count mismatch uses `SEMANTIC_MISMATCH` for negation.
Malformed targets, ambiguity, unavailable providers, and timeouts remain errors, including under `.not`.

## Semantic Conditions

Conditions are read-only client operations over snapshots and existing semantic events.
They add no application socket messages, capabilities, or public event fields.
The application socket remains version 1.

```bash
terma wait-semantic app enabled submit
terma assert-semantic app focused editor
terma wait-semantic app enabled --role button --label "Save Changes" --within profile
terma assert-semantic app available --label "Profile"
terma assert-semantic app absent --selector '{"role":"dialog","name":"Profile"}'
```

`STATE` is `available`, `absent`, `enabled`, `disabled`, `focused`, or `unfocused`.
`available` includes disabled controls.
`absent` requires an actual provider snapshot without the control.
The unavailable-provider empty fallback cannot establish absence.
The other four states require a present control with the requested disabled or focus state.
Control matching uses the exact node `id` of 1–256 UTF-8 bytes, or the selector rules above.
Optional `--element N` requires a matching nonnegative JavaScript safe integer and rejects replacements with the same ID.
An element guard cannot accompany `absent`.
Use positional `NAME STATE` before target flags.
Choose a positional ID, `--role ROLE [--label NAME]`, `--label NAME`, or `--selector JSON`.
`--within ID` scopes the role/label shorthand to one exact ancestor ID.
Do not combine `--selector` with positional ID or shorthand target flags.

Both commands accept `--window NAME` or `--pane ID`, but not both.
They resolve and bind one stable pane before checking state.
Without a pane or window target, they bind the current active pane; direct sessions use pane 0.
Later selection changes or pane moves do not retarget the check.
Neither command sends input, performs semantic actions, or changes workspace selection.

Conditions require the OpenTUI host and `semantic.snapshot`.
A snapshot-only provider can satisfy the initial check.
Waiting for later changes requires `semantic.events`.
A late provider can establish state through a baseline event.
The wait checks state, subscribes, and checks again before waiting.
It then reads fresh snapshots only after semantic changes, without polling.
Control-specific `semantic.controls` notifications are not required.
Existing text waits remain unchanged.

`wait-semantic` uses `--timeout`, defaulting to 5000 ms.
`assert-semantic` checks once with `--deadline-ms`, defaulting to 1000 ms.
Both accept 1–30000 ms and include all operation phases in that deadline.
A false assertion, timeout, provider error, target loss, or subscription loss fails with an actionable error.
See [failure diagnostics](#failure-diagnostics) for observed state, selection details, and privacy limits.
Present matches return `{control, state, pane, element}` with the resolved ID and element.
ID-based absence returns `{control, state: "absent", pane}`.
Selector-based absence returns only `{state: "absent", pane}`, without `control` or `element`.

MCP exposes these read-only tools with the same limits and success fields:

| Tool | Arguments |
| --- | --- |
| `wait_semantic` | `{name, state, control?, selector?, element?, pane?, window?, timeoutMs?}` |
| `assert_semantic` | `{name, state, control?, selector?, element?, pane?, window?, deadlineMs?}` |

Supply exactly one of `control` or a direct `selector` object, not a JSON string.
Named-session waits, assertions, and collection reads require v15, or v18 when any selector or scope uses `last`, `has`, or `hasNot`.

Rust exposes asynchronous `session::conditions::wait_semantic_in` and synchronous `assert_semantic_in`.
See [the Rust API](rust-library.md#semantic-conditions) for their signatures and match types.

## Failure Diagnostics

State and count failures report the expected state or count, the observed result, and the bound pane when available.
Selection details identify the target or the failed `within` scope.
Scope numbers start at 1, with the outermost scope first.
For a nested filter's scope ambiguity, diagnostics also identify `has` or `hasNot`.
Candidate counts show the applicable `role`, `name`, `has`, `hasNot`, and position stages.
An out-of-range index reports the requested index and the number of matches before positioning.
Ambiguity errors report the match count.
To narrow an ambiguous match, add a name, scope, or descendant filter.
Use an explicit position only when snapshot order is the intended choice.
State and element guards do not narrow matches.

Diagnostics use the snapshot already read for that check.
Wait timeouts use the last observation; formatting the error does not request another snapshot or poll.
New diagnostics do not include label, role, or ID values, selector inputs, arbitrary provider text, or raw snapshots.
Failure artifacts can still contain sensitive application data.
Error codes, success receipts, RPC methods, and protocol versions remain unchanged.

## Semantic Actions

Applications opt in by adding `semantic.actions` alongside `semantic.snapshot` in the version 1 hello.
OpenTUI nodes can then include `actions`, an array of supported names such as `["focus","activate"]`.
Do not infer an action from a label or role. The client must have permission to perform it.

CLI accepts positional `NAME ACTION` followed by the same target forms as conditions:

```bash
terma act app activate --role button --label "Save Changes" --within profile
terma act app focus --label "Email"
terma act app activate --selector '{"role":"button","name":"Save Changes","within":[{"role":"dialog","name":"Profile"}]}'
```

MCP keeps `semantic_action` and accepts `{name, action, control?, selector?, element?, pane?, window?, deadlineMs?}`.
Supply exactly one of `control` or `selector`.
Plain named selector actions, including exact name constraints, require daemon v16.
Actions with an index on the target or any scope, including `--first`, require v17.
Named operations using `last`, `has`, or `hasNot` on any selector or scope require v18; restart older daemons when requested.
Exact-ID action compatibility stays unchanged. No application protocol capability or version changes.

Terma resolves role and name from a fresh provider snapshot in the bound pane.
It then dispatches one exact ID action, guarded by that snapshot's element, in the same pane.
Discovery and dispatch use the same provider connection. A replacement provider cannot receive an action selected from the previous provider's snapshot.
An explicit element guard must also match.
There is no mouse fallback, retry, or replay.
The ID and element guard rejects replacements, but does not make the name or role atomic with dispatch.
If the same element changes name or role after discovery, the action can still run.

Terma sends a single request with a unique connection-local request `id` and an absolute deadline in Unix milliseconds:

```json
{"type":"semantic.action","id":2,"action":"activate","control":"submit","element":42,"deadlineUnixMs":1900000000000}
```

`control` is the exact current snapshot node ID (1–256 UTF-8 bytes). The optional `element` is a nonnegative JavaScript safe integer.
Match both when supplied. Reject expired requests, unavailable controls, disabled nodes, stale elements, and unsupported actions before dispatch.
`focus` sets application focus. `activate` invokes the handler registered for that control. Neither synthesizes terminal input.

After success, return the exact action and control and the actual element in a result envelope:

```json
{"type":"result","id":2,"value":{"action":"activate","control":"submit","element":42}}
```

For a rejection or handler failure, return the same `error` envelope as for a snapshot.
The OpenTUI adapter reports `INVALID_REQUEST`, `DEADLINE_EXCEEDED`, `ACTION_UNSUPPORTED`, `CONTROL_NOT_FOUND`, `CONTROL_DISABLED`, or `STALE_ELEMENT` before dispatch.
`ACTION_BUSY` means another action is still running, even if the client has reconnected.
`FOCUS_FAILED` means the target did not receive focus. `ACTION_FAILED` means the handler failed and may have already changed state.

Terma accepts only a matching receipt. It never replays an action on reconnect.
If the connection closes or the deadline expires after dispatch, the app may still finish the action.
Check the resulting application state before requesting another activation.
Watch notifications can arrive during a request and are not an acknowledgment.

## Semantic Events

After hello/ready, Terma enables observation only when interested semantic listeners exist:

```json
{"type":"semantic.watch","enabled":true}
```

No watch acknowledgment is required. The provider establishes a local baseline and sends one notification when observation starts:

```json
{"type":"semantic.changed","changes":["baseline"]}
```

Do not send a startup baseline before watch starts.
While enabled, send notifications only when semantic state changes:

```json
{"type":"semantic.changed","changes":["added","focused"]}
```

`changes` must contain 1–10 lowercase strings from this exact set:
`baseline`, `added`, `removed`, `focused`, `blurred`, `enabled`, `disabled`, `updated`, `completed`, `opened`.
Do not include aliases, arbitrary text, IDs, labels, or snapshots in `changes`.
Providers may combine changes. Terma combines distinct changes between daemon turns.

When the last interested listener leaves, Terma sends:

```json
{"type":"semantic.watch","enabled":false}
```

Stop observation until enabled again. After reconnect and hello/ready, Terma enables watch again if listeners remain.
The OpenTUI adapter removes watch hooks and discards queued work on closure. Application callbacks already running can finish.
Each new observation establishes a fresh baseline. Snapshot requests remain independent of watch state.

### Control filters

Providers that also advertise `semantic.controls` can receive an optional `controls` list on the private socket:

```json
{"type":"semantic.watch","enabled":true,"controls":["submit","editor"]}
```

The list replaces all previous selections. Omission clears it. Accept up to 64 distinct, exact node IDs of 1–256 UTF-8 bytes each.
If observation is already active, keep the current baseline. Do not send a new baseline when the list changes.
Continue to send the usual aggregate notifications. For each selected node that changed, also send its own changes:

```json
{"type":"semantic.changed","control":"submit","changes":["focused"]}
```

Never attribute `baseline` or a global signal to an individual control. Never send control frames to a host without explicit selections.
Terma uses only the targeted frame for a control match. It omits the ID from public events.
With an older provider, a control subscription carries lifecycle events only. Change-only filters still work.

### Public subscriptions

CLI `terma events NAME --semantic [--window WINDOW | --pane ID]` subscribes to semantic-only events.
MCP `subscribe_events` and native `events/stream` arguments accept `semantic: true`.
Rust exposes `session::events::subscribe_semantic` with the same arguments as `subscribe`.
Specify `--change focused,completed --control submit`, MCP `changes: ["focused","completed"], control: "submit"`, or Rust `subscribe_semantic_filtered` with `SemanticFilter`.
Changes match any selected name and must come from the selected control if specified. Lifecycle events are never filtered.
These streams contain semantic and lifecycle activity only, with no PTY activity or replay.
CLI, Rust, and MCP tools emit `ready` first; native MCP uses `notifications/events/active` instead.
Start the session or workspace with `--host opentui`. Other launches reject semantic subscriptions.
Until a provider advertises `semantic.events`, the stream carries only lifecycle events.
The baseline marks the start of provider observation, not each additional subscription.
Default activity subscriptions stay unchanged.

```json
{"seq":1,"kind":"semantic","pane":0,"cols":80,"rows":24,"changes":["added"]}
```

MCP tools pull queued daemon events through `next_event` and remain available to clients without native Events support.
For supporting clients, `terma mcp` also exposes the MCP Events beta extension over stdio.
Discover with `server/discover` using protocol version `2026-07-28` and the `io.modelcontextprotocol/events` client extension.
Send both values in request `_meta` on every request; see the [README example](../README.md#native-mcp-events).
`events/list` advertises `terma.session` with `delivery: ["push"]`.
For semantic activity, open `events/stream` with
`{name: "terma.session", arguments: {name: "app", semantic: true}, cursor: null}`.
`notifications/events/event` carries the unchanged Terma event in `params.data`, starting at `seq: 1` and including `closed`.
Stream notifications correlate through `params._meta["io.modelcontextprotocol/subscriptionId"]`, equal to the stream request ID.
Cancel only that stream with `notifications/cancelled {requestId}`.
Native delivery changes neither the version 1 application protocol nor its watch lifecycle.
It does not add replay, snapshots, or text to activity events.

## Security

The socket and its runtime directory are readable only by the current Unix user. Semantic snapshots
are application output and must be treated as untrusted JSON. They may contain sensitive UI state;
do not persist or publish them without the same care as terminal captures and recordings.
MCP clients need explicit support for the Events extension and long-lived notification streams.
Delivery alone does not wake an agent or authorize input or other actions.
