# External Driver Protocol

External agent tooling can keep multiple embedded sessions alive through a versioned JSON Lines protocol over stdin/stdout:

```bash
terma driver
```

The driver writes a `hello` message with protocol and Terma versions, then accepts typed operations: `launch`, `status`, `send`, `mouse`, `waitForText`, `waitForIdle`, `waitForExit`, `capture`, `logs`, `recording`, `resize`, `stop`, and `shutdown`. It is intended for clients such as the TypeScript test client, while the shell-facing flat commands remain convenient for individual workflows.

Each request has a numeric `id`, a `method`, optional `params`, and a `sessionId` for every method
except `launch` and `shutdown`. Each line receives exactly one response or error with the same `id`:

```json
{"type":"response","id":1,"result":{"sessionId":"app"}}
{"type":"error","id":2,"error":{"code":"REQUEST_FAILED","message":"session app has exited"}}
```

Malformed JSON or request shapes use `INVALID_REQUEST`; input read failures use `READ_ERROR` with a
null `id`; valid operations that fail use `REQUEST_FAILED`. Adding backward-compatible optional
fields does not change the protocol version. Breaking request, response, or lifecycle semantics must
increment `protocolVersion`; clients reject unsupported versions rather than guessing compatibility.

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
