# Semantic controls

Use these commands when an application exposes controls to Terma. For ordinary terminal applications, use [screen text and keys](sessions.md#drive-a-live-session).

Start with a [snapshot](#semantic-ui-snapshots). Check the control's [actions](#semantic-actions) before sending one.
Use [selectors](#role-and-accessible-name-selectors) to find controls, [collections](#semantic-collections) to check counts, and [conditions](#semantic-conditions) to wait for state.
For application integration, see the [OpenTUI adapter](../packages/opentui/README.md).

## Semantic UI Snapshots

Terma gives applications launched with `--host opentui` a private
`TERMA_SEMANTIC_SOCKET`. Applications may connect to it and provide structured UI semantics
without changing terminal output:

```bash
terma start demo --host opentui -- my-tui
terma show demo --format semantic
```

Applications that do not implement the protocol continue to work normally; semantic output is an
empty snapshot. Build the local adapter with `bun run build:npm` from this checkout.
In the consuming application, add this checkout's `packages/opentui` directory as a local dependency.
The adapter supports OpenTUI 0.4.x from 0.4.1 and 0.9.x from 0.9.17.
The adapter exports from `@terma/opentui`; pass it the live renderer:

```ts
import { provideTerma } from "@terma/opentui"

const semanticProvider = provideTerma(renderer, {
  application: { name: "my-tui", version: "1.0.0" },
  semantics: {
    profile: { role: "dialog", name: "Profile" },
    save: { role: "button", name: "Save Changes" },
  },
})

renderer.once("destroy", () => semanticProvider.close())
```

Explicit metadata supplies role and accessible name without changing visible text.
It also includes visible, non-interactive containers in the semantic tree.
`semanticSnapshot(renderer, { semantics })` accepts the same metadata.
Snapshot v1 nodes can include `parent`, the nearest semantic ancestor's ID.

See [docs/semantic-protocol.md](semantic-protocol.md) for the version 1 handshake, snapshots,
opt-in actions and events, limits, and timeout behavior.

### Semantic Actions

Applications choose which actions to expose. For example, an app with a `submitForm` function can register it for the `submit` control:

```ts
provideTerma(renderer, {
  application: { name: "my-tui" },
  actions: { focus: true, activate: { submit: submitForm } },
})
```

Inspect each node's `actions`. Target its exact ID or discover it by role and accessible name.
If the current `submit` node has `element: 42`, you can require that element before activation:

```bash
terma show demo --format semantic
terma act demo focus editor
terma act demo activate submit --element 42
terma act demo activate --role button --label "Save Changes" --within profile
terma act demo focus --label "Email"
```

MCP `get_semantic_snapshot {"name":"demo"}` returns `{snapshot}`.
Call `semantic_action` with `{"name":"demo","action":"activate","control":"submit","element":42}`.
Or use `{"name":"demo","action":"activate","selector":{"role":"button","name":"Save Changes","within":[{"control":"profile"}]}}`.
Supply exactly one of `control` or a direct `selector` object.
Both CLI and MCP actions return a receipt with `action`, `control`, and `element`.
Use the same `--pane` or `--window` (MCP `pane` or `window`) for discovery and action. Neither changes workspace selection.

The default action deadline is 1000 ms. Set `--deadline-ms` or `deadlineMs` to 1–30000 ms.
If the connection drops or the deadline expires, check the app before repeating an action. The handler might have run.
Restart older daemons before using actions. Applications without `semantic.actions` remain read-only through this interface.
Named reads require daemon v15. Plain selector actions require v16; target or scope indexes require v17 for actions.
Any selector or scope using `last`, `has`, or `hasNot` requires v18 for named operations.
Selector actions resolve a fresh provider snapshot, then dispatch once with its exact ID and element in the same pane.
This guards identity, not atomic name or role equality if the same element changes after discovery.
There is no mouse fallback, retry, or replay.

### Role And Accessible Name Selectors

```bash
terma query-semantic app --role button --label Delete --count-only
terma act app activate --role button --label Delete --index 1
```

Position selection is explicit opt-in. Without it, actions and state conditions still require one match.
Role and name match node `role` and `label` exactly and case-sensitively, including label fallbacks.
Both supplied fields must match. IDs, roles, and names each contain 1–256 UTF-8 bytes.
Use positional session and action/state first, then one target form:

```bash
terma act app activate --role button --label "Save Changes" --within profile
terma wait-semantic app enabled --label "Save Changes" --within profile
terma assert-semantic app available --selector '{"role":"button","name":"Save Changes","within":[{"role":"dialog","name":"Profile"}]}'
```

Choose a positional ID, `--role ROLE [--label NAME]`, `--label NAME`, or `--selector JSON`.
`--within ID` scopes role/label shorthand to an exact ancestor.
Do not combine JSON selectors with positional IDs or shorthand flags.
JSON `within` permits at most eight scopes per selector, outermost first.
Each scope uses role, name, or both, or `{control: string}` alone.
Each unpositioned scope must resolve uniquely before searching its strict descendants.
The final target must be a strict descendant of the final scope, not that scope itself.
Role/name targets and scopes accept `index`, `last`, `has`, and `hasNot`; exact-ID scopes accept no modifiers.
`index` is a zero-based integer from 0 through 4294967295.
`last: true` selects the final match and cannot accompany `index`; false is equivalent to omission.
Order follows the provider snapshot's `nodes` array, not tree traversal or screen position.
Role/name and descendant filters run before position selection; state and `element` checks run after it.
A missing scope or out-of-range position means no match; ambiguous unpositioned scopes remain errors.
Unpositioned actions and state conditions reject multiple targets, including `absent` and negated assertions.
With role/label shorthand, use one of `--index N`, `--first`, or `--last`.
Use `--has JSON` and `--has-not JSON` for one relative selector each.
Do not combine shorthand flags with an ID or `--selector`; use JSON for complex scopes.

`has` requires a matching strict descendant; `hasNot` requires none.
Each relative selector searches inside its candidate in the same snapshot and session, never the candidate, siblings, or ancestors.
All constraints use AND. Multiple matching descendants satisfy `has`.
Relative selectors support full selectors, including `within`, positions, and nested filters, or `{control: string}` alone.
Inner scopes must resolve uniquely inside each candidate unless explicitly positioned.
Inputs permit 32 selector steps total, including roots, scopes, and relative IDs, with eight nested filter edges per branch.
Nulls and unknown fields are rejected; errors do not expose labels.

For example, find the Personal Account row, then activate its Edit button:

```bash
terma act app activate --selector '{"role":"button","name":"Edit","within":[{"role":"row","has":{"name":"Personal Account"},"hasNot":{"role":"alert"},"index":0}]}'
```

With `@terma/test`, keep the relative locators in the same session and filter before selecting a position:

```ts
await session.getByRole("row")
  .filter({
    has: session.getByLabel("Personal Account"),
    hasNot: session.getByRole("alert"),
  })
  .first()
  .getByRole("button", { name: "Edit" })
  .click()
```

### Semantic Collections

```bash
terma query-semantic app --role button --label Delete
```

Each read takes one fresh snapshot, without watching, polling, or actions.
The reply is `{pane, count, items: [{control, element, disabled, focused}]}`, without labels.
`--count-only` omits `items`; otherwise empty results include `items: []`.
ID and positioned targets return zero or one item. A missing provider is an error, never zero.
Use `--deadline-ms` for a 1–30000 ms deadline; the default is 1000 ms.
Use `--window` or `--pane` to target a workspace.
MCP `query_semantic` accepts `{name, control?, selector?, countOnly?, deadlineMs?, window?, pane?}` with exactly one target.

Use exact-count checks instead of repeatedly reading collections:

```bash
terma wait-count app 3 --role row
terma assert-count app 0 --role dialog --label "Profile"
```

Both accept the query's ID, selector, filters, position, scope, and pane/window targets.
They count every match, including disabled controls, and return only `{pane, count}`.
`COUNT` is an integer from 0 through 4294967295; no state, element, or count-only option applies.
`wait-count` uses `--timeout` (5000 ms); `assert-count` uses `--deadline-ms` (1000 ms), each within 1–30000 ms.
Assertions read once. Waits check, subscribe, and recheck, then read only after semantic changes, without polling.
A snapshot-only provider can satisfy the initial check; pending waits require `semantic.events`.
A disconnected or missing provider cannot prove zero. Checks keep the same bound pane.
MCP `wait_semantic_count` takes `{name, count, control?, selector?, timeoutMs?, window?, pane?}`.
MCP `assert_semantic_count` uses `deadlineMs?` instead of `timeoutMs?`; both require exactly one target.
Collections, positions, and filters add no application socket messages or capabilities; its protocol remains v1.

### Semantic Conditions

Check application state without sending input or performing semantic actions:

```bash
terma wait-semantic app enabled submit
terma assert-semantic app focused editor
terma wait-semantic workspace enabled submit --pane 3 --element 42 --timeout 10000
terma wait-semantic app enabled --role button --label "Save Changes" --within profile
```

Use an exact snapshot node ID or a [role/name selector](#role-and-accessible-name-selectors).

| State | Required snapshot state |
| --- | --- |
| `available` | The control exists, even when disabled. |
| `absent` | A real provider snapshot does not contain the control. |
| `enabled` / `disabled` | The control exists and has the requested disabled state. |
| `focused` / `unfocused` | The control exists and has the requested focus state. |

Both commands accept `--window NAME` or `--pane ID`, but not both.
They bind the resolved pane once, even when workspace selection changes or the pane moves.
Without a pane or window target, they bind the current active pane. Direct sessions use pane 0.
Use the same pane for discovery and checks.
Optional `--element N` rejects replacement controls with the same ID.
It accepts nonnegative JavaScript safe integers and cannot accompany `absent`.

`wait-semantic` defaults to 5000 ms through `--timeout`.
`assert-semantic` checks once with a 1000 ms default read deadline through `--deadline-ms`.
Both limits accept 1–30000 ms and cover the complete operation.
Success prints one JSON object, for example:

```json
{"control":"submit","state":"enabled","pane":3,"element":42}
```

An ID-based `absent` match retains `control` and omits `element`.
A selector-based `absent` match returns only `{state: "absent", pane}`.
All other successful matches include the resolved `control` and `element`.
A false assertion, wait timeout, provider error, lost target, or lost subscription fails with an actionable error.
Failure diagnostics report expected and observed state or count, with pane and selection-stage counts when available.
They identify the target or failed 1-based scope, without label, role, or ID values, selector inputs, or raw snapshots.
Wait errors use the last observation, without another snapshot read.
See [failure diagnostics](semantic-protocol.md#failure-diagnostics) for ambiguity guidance and privacy limits.

Launch with `--host opentui`; conditions require `semantic.snapshot`.
An unavailable provider is not proof of absence, even when ordinary snapshot reads return an empty fallback.
A real empty provider snapshot can prove absence.
A snapshot-only provider can satisfy the initial check.
Waiting for later changes requires `semantic.events`; a late provider can establish its state through a baseline event.
The wait checks state, subscribes, and checks again before waiting.
It then reads fresh snapshots only after semantic changes, without polling.
These checks remain read-only and do not change workspace selection.
Existing text `wait` behavior and public event fields stay unchanged.

| MCP tool | Arguments |
| --- | --- |
| `wait_semantic` | `{name, state, control?, selector?, element?, pane?, window?, timeoutMs?}` |
| `assert_semantic` | `{name, state, control?, selector?, element?, pane?, window?, deadlineMs?}` |

For example, call `wait_semantic` with `{"name":"app","state":"enabled","control":"submit"}`.
Call `assert_semantic` with `{"name":"app","state":"focused","control":"editor"}`.
For role/name discovery, replace `control` with `"selector":{"role":"button","name":"Save Changes"}`.
Supply exactly one of `control` and `selector`.
MCP uses the same limits, state meanings, selectors, and success fields.
Rust callers use [`session::conditions`](rust-library.md#semantic-conditions).
