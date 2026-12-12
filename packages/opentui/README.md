# @terma/opentui

Expose semantic snapshots and live semantic changes from an OpenTUI application controlled by Terma.
Use OpenTUI 0.4.x from 0.4.1 or 0.9.x from 0.9.17. OpenTUI 0.9.17 requires Bun 1.3.14 or newer, or Node 26.4 or newer.

```bash
bun add @terma/opentui @opentui/core
```

Pass the application's live `CliRenderer` during startup:

```ts
import { provideTerma } from "@terma/opentui"

const terma = provideTerma(renderer, {
  application: { name: "my-tui", version: "1.0.0" },
})
```

Outside Terma the integration is a no-op.
Launch the application with Terma's OpenTUI host profile, then inspect the semantic tree:

```bash
terma start app --host opentui -- my-tui
terma show app --format semantic
terma events app --semantic
terma events app --semantic --control submit --change focused,completed
```

The package walks the live OpenTUI render tree and consistently discovers visible focused editors,
focusable controls, and reachable mouse targets. It derives roles, labels, focus state, and live
numeric element handles without requiring every application to maintain its own walker.

`elements(renderer)` and `semanticSnapshot(renderer)` are also exported for tests and custom
integrations.

## Semantic actions

Providers are read-only by default. To enable focus and expose a specific activation handler, pass `actions` at startup:

```ts
const terma = provideTerma(renderer, {
  application: { name: "my-tui" },
  actions: {
    focus: true,
    activate: { submit: submitForm },
  },
})
```

Here `submitForm` is the application's own function. It can return `void` or `Promise<void>`.
Only register handlers that a local Terma client may invoke. Keep authorization and validation inside the app.
`focus: true` permits focus on eligible controls. A mouse listener alone does not permit activation.

Read `terma show app --format semantic` for node `actions`. Use `terma act app focus editor` or `terma act app activate submit`.
Pass `--element` with the node's current numeric handle to reject a replacement. IDs match exactly, including any suffix.
The provider checks the live tree before dispatch. If an action times out, its handler may still finish.

## Semantic events

`provideTerma` observes rendered semantic state only while Terma requests semantic events.
It reads the UI on OpenTUI's `frame` event, after the renderer presents the frame.
It does not poll or take background snapshots when no semantic subscriber exists.

Each watch starts with one `baseline` event.
Later events report `added`, `removed`, `focused`, `blurred`, `enabled`, `disabled`, or `updated` changes.
Label and role changes produce `updated`.
Terma treats a control as disabled if it or an ancestor sets `disabled: true` or `enabled: false`.
Snapshots, change notifications, actions and semantic conditions use the same effective state.
Use `terma wait-semantic app enabled submit` to wait for that state or `terma assert-semantic app enabled submit` to check once.

Send an application-specific signal when an operation completes or opens a view:

```ts
terma.notify("completed", "submit")
terma.notify("opened")
```

`notify` accepts any `SemanticChange` except `baseline`, which the provider sends automatically.
The optional second argument is an exact semantic snapshot `id`. Targeted signals also reach unfiltered subscribers.
Without the ID, a signal cannot match `--control`. Changing control selections does not restart observation.
It has no effect while observation is off.
The package exports the `Provider` and `SemanticChange` types.

The private socket carries IDs only for controls that Terma explicitly requests.
Public notifications contain only fixed change names, never node IDs, labels, or snapshots.
The provider combines repeated changes within one event-loop turn and waits for socket drain under backpressure.
It removes render hooks when watching stops, the socket disconnects, or the provider closes.
A reconnect needs a new watch and starts a new baseline.
Renderer destruction closes the provider automatically.
Call `terma.close()` to stop the integration earlier.

Snapshot-only hosts still work without enabling semantic events.

This package is released with Terma's fixed-version package group. See the repository's
`docs/releasing.md` process rather than publishing this directory directly.
