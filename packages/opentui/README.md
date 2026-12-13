# @reyamira/terma-opentui

Make an OpenTUI application available to Terma's semantic queries, state waits, and explicit actions.
Use this adapter to test controls by role or accessible name instead of screen coordinates.

Run `npm install @reyamira/terma-opentui` in your OpenTUI project. See the [installation guide](https://terma.reyamira.com/docs/install/#opentui) for supported versions.
[Install the Terma CLI](../../docs/install.md#install-the-cli) for the commands below.

Use OpenTUI 0.4.x from 0.4.1 or 0.9.x from 0.9.17.
OpenTUI 0.9.17 requires Bun 1.3.14 or newer, or Node 26.4 or newer.

Pass the application's live `CliRenderer` during startup:

```ts
import { provideTerma, semanticSnapshot } from "@reyamira/terma-opentui"

const terma = provideTerma(renderer, {
  application: { name: "my-tui", version: "1.0.0" },
  actions: { focus: true, activate: { submit: submitForm } },
})
```

Here `renderer` is the application's live `CliRenderer`, and `submitForm` is its submit handler.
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

The startup examples below are alternatives; use one `provideTerma` call for each renderer.

## Roles And Accessible Names

Set explicit metadata by renderable ID when inferred roles or labels do not describe the UI:

```ts
const semantics = {
  profile: { role: "dialog", name: "Profile" },
  save: { role: "button", name: "Save Changes" },
}
const terma = provideTerma(renderer, {
  application: { name: "my-tui" },
  semantics,
  actions: { activate: { save: saveProfile } },
})
const snapshot = semanticSnapshot(renderer, { semantics })
```

Metadata supplies node `role` and `label` without changing visible text.
Visible metadata-tagged containers appear even when they are not interactive.
Snapshot v1 nodes can include `parent`, the nearest semantic ancestor's ID.
Roots omit `parent`; ancestry skips renderables absent from the semantic snapshot.
ID discovery and label fallbacks also work with explicit metadata.

```bash
terma act app activate --role button --label "Save Changes" --within profile
terma wait-semantic app enabled --role button --label "Save Changes" --within profile
terma assert-semantic app available --label "Profile"
terma query-semantic app --role button --label Delete --count-only
terma wait-count app 3 --role row
terma assert-count app 0 --role dialog --label "Profile"
terma act app activate --role button --label Delete --index 1
```

Selectors match exact, case-sensitive roles and accessible names; both fields must match when supplied.
Each role, name, and control ID contains 1–256 UTF-8 bytes.
`--within ID` searches strict descendants of that exact ancestor, not the ancestor itself.
Use `--selector JSON` for up to eight nested scopes, outermost first:

```bash
terma act app activate --selector '{"role":"button","name":"Save Changes","within":[{"role":"dialog","name":"Profile"}]}'
```

Each unpositioned scope must uniquely resolve before descendant matching; a missing scope means no matching descendant.
Unpositioned actions and state conditions reject multiple targets before state or element filtering, even for `absent`.
Role/name selectors and scopes accept `index`, `last`, `has`, and `hasNot`.
Exact-ID scopes and relative IDs use `{control: string}` alone, without modifiers.
`index` is an integer from 0 through 4294967295.
`last: true` selects the final match and cannot accompany `index`; false is equivalent to omission.
`has` requires at least one matching strict descendant; `hasNot` requires none.
Each takes a full relative selector, including scopes, positions, and nested filters, or `{control: string}` alone.
Filters run inside each candidate in the same snapshot and session, excluding self, siblings, and ancestors.
All constraints use AND; inner scopes resolve uniquely inside each candidate unless explicitly positioned.
Inputs permit 32 selector steps total, including roots, scopes, and relative controls, and eight nested filter edges per branch.
Nulls and unknown fields are rejected.
Positions use provider snapshot `nodes` array order, not tree traversal or visual order.
Role/name and descendant filters run before positions; disabled, focused, and element checks run after positions.
Those checks never select another node.
A missing scope or out-of-range position means no match; ambiguous unpositioned scopes remain errors.
With role/label shorthand, use one of `--index N`, `--first`, or `--last`.
`--has JSON` and `--has-not JSON` each accept one relative selector object.
Do not combine shorthand flags with an ID or `--selector`; use JSON for complex scopes.

For example, find the Personal Account row, then activate its Edit button:

```bash
terma act app activate --selector '{"role":"button","name":"Edit","within":[{"role":"row","has":{"name":"Personal Account"},"index":0}]}'
```

`query-semantic NAME [ID]` takes one immediate fresh snapshot, without watching, polling, or actions.
Its JSON reply is `{pane, count, items: [{control, element, disabled, focused}]}`, without labels.
`--count-only` omits `items`; otherwise empty results include `items: []`.
ID and positioned targets yield zero or one item; unpositioned final selectors can return many in snapshot array order.
A missing provider is an error, never zero.
Use `--deadline-ms` to change the 1000 ms default within 1–30000 ms, and `--window` or `--pane` for targeting.
Collections, positions, and filters use application socket and snapshot formats v1 without additional capabilities.
See the [semantic protocol reference](../../docs/semantic-protocol.md) for full selector and wire rules.

`wait-count NAME COUNT [ID]` and `assert-count NAME COUNT [ID]` reuse query targets and return only `{pane, count}`.
They count every match, including disabled controls; `COUNT` accepts integers from 0 through 4294967295.
State, element, and count-only options do not apply.
Waits use `--timeout` (5000 ms); assertions use `--deadline-ms` (1000 ms), each within 1–30000 ms.
Assertions read once. Waits check, subscribe, and recheck, then read only after semantic changes, without polling.
A snapshot-only provider can satisfy the initial check; pending waits require `semantic.events`.
A missing or disconnected provider cannot prove zero.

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
Selector actions resolve a fresh snapshot, then dispatch once with its exact ID and element in the same pane.
This guards identity, not name or role changes on the same element after the snapshot.
No action uses mouse fallback or automatic retries.
Named reads require daemon v15. Plain selector actions require v16; any target or scope index requires v17 for actions.
Named operations using `last`, `has`, or `hasNot` on any selector or scope require v18.
Exact-ID actions do not require selector support.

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
Closing the provider stops queued work. It cannot cancel an application callback that already started.
Renderer destruction closes the provider automatically.
Call `terma.close()` to stop the integration earlier.

