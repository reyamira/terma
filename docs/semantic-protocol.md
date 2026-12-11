# Application Semantic Protocol

Terma can read optional structured UI state from a cooperating application. The
application protocol is separate from terminal output and is available only to commands launched
with the OpenTUI host profile.

## Transport

Terma creates an owner-only Unix stream socket and passes its absolute path to the child
as `TERMA_SEMANTIC_SOCKET`. The variable is reserved: ordinary and nested launches remove any
inherited value, while each `--host opentui` launch receives a fresh socket.

Messages are UTF-8 JSON followed by `\n`. A message may contain at most 8 MiB. The application must
connect and send its handshake within five seconds of the socket being accepted:

```json
{"type":"hello","protocolVersion":1,"application":{"name":"my-tui","version":"1.0.0"},"capabilities":["semantic.snapshot","semantic.events"]}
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
`element`, `focused`, and `disabled` fields.

`terma show NAME --format semantic` uses `--deadline-ms` as one absolute deadline across the named
session request and application response; the default is 1000 ms. A timeout closes the provider
connection so a late reply cannot be mistaken for a later request. Providers should reconnect after
an established connection closes. The official OpenTUI adapter does this automatically.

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
Aliases, arbitrary text, IDs, labels, and snapshots are not allowed.
Providers may combine changes. Terma combines distinct changes between daemon turns.

When the last interested listener leaves, Terma sends:

```json
{"type":"semantic.watch","enabled":false}
```

Stop observation until enabled again. After reconnect and hello/ready, Terma enables watch again if listeners remain.
Each new observation establishes a fresh baseline. Snapshot requests remain independent of watch state.

CLI `terma events NAME --semantic [--window WINDOW | --pane ID]` subscribes to semantic-only events.
MCP `subscribe_events` accepts `semantic: true`; Rust exposes `session::events::subscribe_semantic` with the same arguments as `subscribe`.
These streams contain only `ready`, `semantic`, `exit`, `removed`, and `closed`, with no PTY activity or replay.
Start the session or workspace with `--host opentui`. Other launches reject semantic subscriptions.
Until a provider advertises `semantic.events`, the stream carries only lifecycle events.
The baseline marks the start of provider observation, not each additional subscription.
Default activity subscriptions stay unchanged.

```json
{"seq":1,"kind":"semantic","pane":0,"cols":80,"rows":24,"changes":["added"]}
```

MCP clients pull queued daemon push events through `next_event`.
This uses existing MCP tools, not unsolicited MCP notifications, a protocol upgrade, or MCP tasks.

## Security

The socket and its runtime directory are readable only by the current Unix user. Semantic snapshots
are application output and must be treated as untrusted JSON. They may contain sensitive UI state;
do not persist or publish them without the same care as terminal captures and recordings.
