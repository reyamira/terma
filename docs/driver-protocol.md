# External Driver Protocol

External agent tooling can keep multiple embedded sessions alive through a versioned JSON Lines protocol over stdin/stdout:

```bash
terma driver
```

The driver writes a `hello` message with protocol and Terma versions, then accepts typed operations:
`launch`, `status`, `send`, `mouse`, `waitForText`, `waitForIdle`, `waitForExit`, `capture`, `logs`, `recording`, `resize`, `semanticAction`, `assertSemantic`, `waitSemantic`, `querySemantic`, `waitSemanticCount`, `assertSemanticCount`, `stop`, and `shutdown`.
It serves clients such as `@reyamira/terma-test`; flat CLI commands remain available for individual workflows.

Each request has a numeric `id`, a `method`, and optional `params`. Every method except `shutdown` requires a top-level `sessionId`.
For `launch`, choose an unused ID. Later calls use that ID only within the same driver process.
Shared operations use the same terminal behavior as named sessions, but their wire formats can differ. For example, `send` takes `{type: "text", value: "hello"}` and returns `null`.
Each request receives exactly one response or error with the same `id`.
Responses can arrive out of order; correlate them by `id`, not request order:

```json
{"type":"response","id":1,"result":{"sessionId":"app"}}
{"type":"error","id":2,"error":{"code":"REQUEST_FAILED","message":"session app has exited"}}
```

Malformed JSON or request shapes use `INVALID_REQUEST`; input read failures use `READ_ERROR` with a null `id`.
Only an immediate semantic assertion's genuine state or count mismatch uses `SEMANTIC_MISMATCH`.
Other operation failures, including semantic wait timeouts and provider failures, use `REQUEST_FAILED`.
Adding backward-compatible methods or optional fields does not change protocol version 1.
Breaking request, response, or lifecycle semantics must increment `protocolVersion`.
Clients reject unsupported versions rather than guessing compatibility.

## Example Requests

```json
{"type":"hello","protocolVersion":1,"termaVersion":"<installed-version>"}
{"id":1,"method":"launch","sessionId":"app","params":{"command":["my-terminal-app"],"cols":100,"rows":30,"inheritEnv":false,"env":{"TERM":"xterm-256color"}}}
{"id":2,"method":"waitForText","sessionId":"app","params":{"text":"Ready","timeoutMs":5000}}
{"id":3,"method":"send","sessionId":"app","params":{"input":[{"type":"text","value":"help"},{"type":"key","value":"enter"}]}}
{"id":4,"method":"capture","sessionId":"app","params":{"settleMs":250,"deadlineMs":5000}}
```

Set launch `host` to `"opentui"` for OpenTUI startup probe responses and the private
`TERMA_SEMANTIC_SOCKET` used by compatible semantic snapshot adapters. The socket's separate
application protocol is documented in [semantic-protocol.md](semantic-protocol.md).

Set launch `record` to a recording file path to record the session. Set `recordPointer: true`
with `record` to include structured pointer events in a version 2 recording. Without a recording
path, `recordPointer: true` fails with `REQUEST_FAILED`. Omit `recordPointer` or set it to `false`
to keep the existing recording format. Mouse input does not require recording.

## Capture Semantics

A driver `capture` response contains a structured visible frame, derived `text`, and a completion `reason`: `idle`, `deadline`, `exited`, or `outputclosed`. A test client should normally require `idle` or `exited` instead of accepting a deadline fallback as a stable snapshot.

Raw ANSI is omitted by default; request `includeAnsi: true` for retained transcript bytes or `includeSvg: true` for rendered visual evidence.

## Input Semantics

Driver input is intentionally exact: text, raw bytes, known key values, and single-letter control input are supported without claiming unimplemented key chords.

The `mouse` method takes a gesture directly in `params`, not inside an `input` field:

```json
{"id":5,"method":"mouse","sessionId":"app","params":{"type":"click","x":4,"y":2}}
{"id":6,"method":"mouse","sessionId":"app","params":{"type":"click","x":4,"y":2,"button":"secondary"}}
{"id":7,"method":"mouse","sessionId":"app","params":{"type":"move","x":8,"y":3}}
{"id":8,"method":"mouse","sessionId":"app","params":{"type":"drag","fromX":4,"fromY":2,"toX":8,"toY":3,"steps":10,"paceMs":8}}
```

Coordinates are zero-based integer terminal cells, local to the target session.
`click` uses `primary` by default; `secondary` is the other supported button.
`move` sends one move without a pressed button.
`drag` uses the primary button. `steps` defaults to 10 and must be an integer from 1 through 1000.
`paceMs` defaults to 8 and must be a nonnegative integer.
Total requested inter-event delay, `(steps + 1) * paceMs`, must not exceed 30,000 ms.

The session uses the application's current mouse mode to send input.
The response matches `send`: `{"type":"response","id":5,"result":null}`.
Malformed gesture shapes return `INVALID_REQUEST`.
Invalid gesture options or coordinates outside the session return `REQUEST_FAILED`.
Errors preserve the request `id` and do not end the session worker.

## Semantic Actions And Conditions

These additive protocol version 1 methods require launch `host: "opentui"` and an application provider advertising `semantic.snapshot`.
Actions additionally require `semantic.actions` and support for the requested action on the target control.
No action falls back to keyboard or mouse input.

| Method | Required `params` | Optional `params` |
| --- | --- | --- |
| `semanticAction` | `{action}` and exactly one of `{control}` or `{selector}` | `{element, deadlineMs}` |
| `assertSemantic` | `{state}` and exactly one of `{control}` or `{selector}` | `{element, deadlineMs}` |
| `waitSemantic` | `{state}` and exactly one of `{control}` or `{selector}` | `{element, timeoutMs}` |
| `querySemantic` | Exactly one of `{control}` or `{selector}` | `{countOnly, deadlineMs}` |
| `waitSemanticCount` | `{count}` and exactly one of `{control}` or `{selector}` | `{timeoutMs}` |
| `assertSemanticCount` | `{count}` and exactly one of `{control}` or `{selector}` | `{deadlineMs}` |

Each requires `sessionId`.
The new parameter objects are strict: unknown fields and malformed shapes return `INVALID_REQUEST`.
`control` is an exact node ID of 1–256 UTF-8 bytes.
`selector` is a direct object: `{role?: string, name?: string, index?: number, last?: boolean, has?: SemanticRelative, hasNot?: SemanticRelative, within?: SemanticScope[]}`.
At least one of `role` or `name` is required.
Role/name scopes accept the same fields except `within`; exact-ID scopes use `{control: string}` alone.
`SemanticRelative` is a full selector or `{control: string}` alone; exact IDs accept no modifiers.
`index` is an integer from 0 through 4294967295.
`last: true` selects the final match and cannot accompany `index`; false is equivalent to omission.
Each selector permits at most eight `within` scopes, outermost first.
The full input permits 32 selector steps, including roots, scopes, and relative controls.
Each branch permits eight nested `has`/`hasNot` edges.
Roles, names, and IDs each contain 1–256 UTF-8 bytes; nulls and unknown fields are rejected.
Role and name match exact, case-sensitive node `role` and `label` values, including label fallbacks.
All supplied constraints use AND.
Each unpositioned scope must uniquely resolve before searching its strict descendants.
The target must be a strict descendant of the final scope.
Omitted or empty `within` searches all nodes; a missing scope means no matching descendant.
`has` requires one or more matching strict descendants; `hasNot` requires none.
Relative selectors run inside each candidate in the same snapshot and session, excluding self, siblings, and ancestors.
Inner `within` scopes must resolve uniquely inside each candidate unless explicitly positioned.
Positions use provider snapshot `nodes` array order, not tree traversal or visual order.
Role/name and descendant filters run before positions; state and element checks run after positions.
Missing scopes and out-of-range positions mean no match; ambiguous unpositioned scopes remain errors.
Unpositioned actions and state conditions reject multiple targets before state or element filtering, including `absent`.
No implicit first-match selection occurs.
See [the semantic protocol](semantic-protocol.md#role-and-accessible-name-discovery) for snapshot parent links and provider metadata.
`action` is `"focus"` or `"activate"`.
`state` is `"available"`, `"absent"`, `"enabled"`, `"disabled"`, `"focused"`, or `"unfocused"`.
Optional `element` is a nonnegative JavaScript safe integer that rejects replacement nodes.
It cannot accompany `"absent"`.
`deadlineMs` defaults to 1000; `timeoutMs` defaults to 5000.
Both accept integers from 1 through 30000 and cover the complete operation.
Negative or fractional unsigned values are malformed and return `INVALID_REQUEST`.
Well-formed unsigned values outside operation limits, empty or oversized IDs, and incompatible element guards return `REQUEST_FAILED`.
An element beyond JavaScript's safe integer range is an operation error if it fits the wire's unsigned integer type.

```json
{"id":9,"method":"semanticAction","sessionId":"app","params":{"control":"submit","action":"focus","element":42}}
{"type":"response","id":9,"result":{"action":"focus","control":"submit","element":42}}
{"id":10,"method":"assertSemantic","sessionId":"app","params":{"control":"submit","state":"focused","element":42,"deadlineMs":1000}}
{"type":"response","id":10,"result":{"control":"submit","state":"focused","pane":0,"element":42}}
{"id":11,"method":"waitSemantic","sessionId":"app","params":{"control":"dialog","state":"absent","timeoutMs":5000}}
{"type":"response","id":11,"result":{"control":"dialog","state":"absent","pane":0}}
{"id":12,"method":"assertSemantic","sessionId":"app","params":{"control":"submit","state":"disabled"}}
{"type":"error","id":12,"error":{"code":"SEMANTIC_MISMATCH","message":"expected disabled; observed enabled","observed":{"kind":"present","element":42,"disabled":false,"focused":true}}}
```

Selector requests use the same methods and protocol version:

```json
{"id":13,"method":"semanticAction","sessionId":"app","params":{"action":"activate","selector":{"role":"button","name":"Save Changes","within":[{"role":"dialog","name":"Profile"}]}}}
{"type":"response","id":13,"result":{"action":"activate","control":"save","element":43}}
{"id":14,"method":"waitSemantic","sessionId":"app","params":{"state":"absent","selector":{"role":"dialog","name":"Profile"}}}
{"type":"response","id":14,"result":{"state":"absent","pane":0}}
{"id":19,"method":"semanticAction","sessionId":"app","params":{"action":"activate","selector":{"role":"button","name":"Edit","within":[{"role":"row","has":{"name":"Personal Account"},"hasNot":{"role":"alert"},"index":0}]}}}
```

Reject both targets, neither target, unknown fields, and malformed selector shapes with `INVALID_REQUEST`.
Empty or oversized selector strings and excessive scope depth are operation errors.

`available` includes disabled controls.
All states except `absent` require a matching live control.
`absent` requires a real provider snapshot without a match; an unavailable provider's empty fallback cannot establish absence.
Condition receipts always use `pane: 0`.
ID-based absence retains `control`; selector-based absence omits `control`.
Both absence receipts omit `element`; all other matches include the resolved `control` and `element`.
Failure diagnostics report expected and observed state or count, with pane and selection details when available.
They identify the target or failed 1-based scope and include candidate counts for applicable selection stages.
Ambiguity reports the match count and explains how to narrow the selection.
See [failure diagnostics](semantic-protocol.md#failure-diagnostics) for stage meanings and privacy limits.
New diagnostics omit label, role, and ID values, selector inputs, provider text, and raw snapshots.
These messages do not change error codes, success receipts, methods, or protocol versions.

`SEMANTIC_MISMATCH` errors can include `error.observed` from the same assertion snapshot:

- `{kind: "present", element, disabled, focused}` for a control that exists.
- `{kind: "absent"}` for a missing control.
- `{kind: "count", count}` for an exact-count mismatch.

Older drivers omit this optional field. Do not parse `message` for evidence or copy it to redacted files.

`assertSemantic` reads state once.
Only a genuine state mismatch returns `SEMANTIC_MISMATCH`; invalid guards, stale elements, and unavailable providers are not mismatches.
If an assertion specifies `element`, a missing control also fails the identity check.
Malformed requests return `INVALID_REQUEST`; other semantic operation failures return `REQUEST_FAILED`.
Action receipts confirm the action, control, and actual element, not a subsequent application state.
After an action timeout or disconnect, inspect state before retrying; the handler might have run.
The driver never automatically retries or replays actions.
Selector actions resolve a fresh provider snapshot, then dispatch once using its exact ID and element in the same session.
An explicit element guard must also match.
This guards identity, not atomic name or role equality if the same element changes after the snapshot.
Driver requests use embedded sessions, not named-session daemons.
Plain named selector actions, including name constraints, require daemon v16; any target or scope index requires v17.
Named reads, including indexed waits and assertions, require daemon v15.
Named operations using `last`, `has`, or `hasNot` on any selector or scope require daemon v18.
Exact-ID action compatibility stays unchanged. The application socket remains version 1.

`waitSemantic` checks initially, subscribes, and checks again before waiting.
A snapshot-only provider can satisfy the initial check.
Later changes require `semantic.events`; a late provider can establish readiness through its baseline event.
Subsequent events trigger fresh semantic snapshots without screen polling.
There is no separate readiness response: success means the requested condition matched.

A pending wait does not block other driver requests, including actions on the same session.
Match responses by `id` when requests overlap.
Wait timeout, provider failure, subscription loss, and target loss fail instead of proving absence.
Timeout diagnostics use the last observation, without another snapshot read or polling.
`stop` rejects pending waits for that session; `shutdown` rejects all pending waits.

## Semantic Collections

`querySemantic` is an additive driver protocol version 1 method.
It takes exactly one of `control: string` or `selector: SemanticSelector`, plus optional `countOnly` and `deadlineMs`.
Unknown fields and malformed shapes return `INVALID_REQUEST`.
`countOnly` must be a boolean and defaults to false.
The complete read deadline defaults to 1000 ms and accepts 1–30000 ms.
It requests one immediate fresh provider snapshot, without watching, polling, or actions.
It requires launch `host: "opentui"` and `semantic.snapshot`; a missing provider is an error, never zero.

```json
{"id":15,"method":"querySemantic","sessionId":"app","params":{"selector":{"role":"button","name":"Delete"}}}
{"type":"response","id":15,"result":{"pane":0,"count":2,"items":[{"control":"delete-a","element":51,"disabled":false,"focused":false},{"control":"delete-b","element":52,"disabled":true,"focused":false}]}}
{"id":16,"method":"querySemantic","sessionId":"app","params":{"selector":{"role":"button","name":"Delete","index":9},"countOnly":true}}
{"type":"response","id":16,"result":{"pane":0,"count":0}}
```

Replies are `{pane: number, count: number, items?: Array<{control: string, element: number, disabled: boolean, focused: boolean}>}`.
Driver queries always use pane 0 and never include labels.
`countOnly: true` omits `items`; otherwise `items` is present, including `[]` for no matches.
Unpositioned final selectors can return many items in snapshot array order; exact-ID and positioned targets yield zero or one.
Missing scopes and out-of-range positions produce empty results; ambiguous unpositioned scopes remain errors.
No state or element filtering alters membership. Reads add no app socket messages or capabilities.

### Exact-Count Checks

`waitSemanticCount` and `assertSemanticCount` accept exactly one query target and required `count`, an integer from 0 through 4294967295.
They reject state, element, count-only, and other unknown fields.
Every matching node counts, including disabled controls; unpositioned final selectors may match many nodes.
Intermediate scopes must still resolve uniquely.
Success returns only `{pane: 0, count: number}`, without items or labels.

```json
{"id":17,"method":"waitSemanticCount","sessionId":"app","params":{"selector":{"role":"row"},"count":3,"timeoutMs":5000}}
{"type":"response","id":17,"result":{"pane":0,"count":3}}
{"id":18,"method":"assertSemanticCount","sessionId":"app","params":{"selector":{"role":"dialog","name":"Profile"},"count":0,"deadlineMs":1000}}
{"type":"response","id":18,"result":{"pane":0,"count":0}}
```

`assertSemanticCount` reads one immediate snapshot; `deadlineMs` defaults to 1000.
`waitSemanticCount` checks, subscribes, and rechecks to avoid races; `timeoutMs` defaults to 5000.
Both time limits accept 1–30000 ms for the complete operation.
Later semantic events trigger fresh snapshots, without polling.
A snapshot-only provider can satisfy the initial check; pending waits require `semantic.events`.
A missing or disconnected provider cannot prove zero.
Pending count waits permit overlapping requests and follow the same stop/shutdown rules as state waits.

Only a genuine immediate count mismatch returns `SEMANTIC_MISMATCH`.
Malformed requests use `INVALID_REQUEST`; ambiguity, provider failures, and timeouts use `REQUEST_FAILED`, never a negatable mismatch.
Timeouts report expected and last observed counts, without labels or snapshot contents.
These methods add no application messages or capabilities and do not change either protocol version.

