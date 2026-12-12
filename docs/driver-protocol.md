# External Driver Protocol

External agent tooling can keep multiple embedded sessions alive through a versioned JSON Lines protocol over stdin/stdout:

```bash
terma driver
```

The driver writes a `hello` message with protocol and Terma versions, then accepts typed operations:
`launch`, `status`, `send`, `mouse`, `waitForText`, `waitForIdle`, `waitForExit`, `capture`, `logs`, `recording`, `resize`, `semanticAction`, `assertSemantic`, `waitSemantic`, `stop`, and `shutdown`.
It serves clients such as `@terma/test`; flat CLI commands remain available for individual workflows.

Each request has a numeric `id`, a `method`, optional `params`, and a `sessionId` for every method
except `launch` and `shutdown`. Each line receives exactly one response or error with the same `id`.
Responses can arrive out of order; correlate them by `id`, not request order:

```json
{"type":"response","id":1,"result":{"sessionId":"app"}}
{"type":"error","id":2,"error":{"code":"REQUEST_FAILED","message":"session app has exited"}}
```

Malformed JSON or request shapes use `INVALID_REQUEST`; input read failures use `READ_ERROR` with a null `id`.
Only an immediate semantic assertion's genuine state mismatch uses `SEMANTIC_MISMATCH`.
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
| `semanticAction` | `{control, action}` | `{element, deadlineMs}` |
| `assertSemantic` | `{control, state}` | `{element, deadlineMs}` |
| `waitSemantic` | `{control, state}` | `{element, timeoutMs}` |

Each requires `sessionId`.
The new parameter objects are strict: unknown fields and malformed shapes return `INVALID_REQUEST`.
`control` is an exact node ID of 1–256 UTF-8 bytes.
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
{"type":"error","id":12,"error":{"code":"SEMANTIC_MISMATCH","message":"<state mismatch>"}}
```

`available` includes disabled controls.
All states except `absent` require a matching live control.
`absent` requires a real provider snapshot without that ID; an unavailable provider's empty fallback cannot establish absence.
Condition receipts always use `pane: 0`.
An `absent` receipt omits `element`; other successful condition receipts include it.
Semantic error messages contain no labels or snapshot contents.

`assertSemantic` reads state once.
Only a genuine state mismatch returns `SEMANTIC_MISMATCH`; invalid guards, stale elements, and unavailable providers are not mismatches.
If an assertion specifies `element`, a missing control also fails the identity check.
Malformed requests return `INVALID_REQUEST`; other semantic operation failures return `REQUEST_FAILED`.
Action receipts confirm the action, control, and actual element, not a subsequent application state.
After an action timeout or disconnect, inspect state before retrying; the handler might have run.
The driver never automatically retries or replays actions.

`waitSemantic` checks initially, subscribes, and checks again before waiting.
A snapshot-only provider can satisfy the initial check.
Later changes require `semantic.events`; a late provider can establish readiness through its baseline event.
Subsequent events trigger fresh semantic snapshots without screen polling.
There is no separate readiness response: success means the requested condition matched.

A pending wait does not block other driver requests, including actions on the same session.
Match responses by `id` when requests overlap.
Wait timeout, provider failure, subscription loss, and target loss fail instead of proving absence.
`stop` rejects pending waits for that session; `shutdown` rejects all pending waits.

