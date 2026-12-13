# TypeScript and Vitest

Use `@reyamira/terma-test` to drive your terminal app in an isolated session. Each test can type, wait for a screen change, and check the result without touching a user's workspace.

[Install the client](install.md#typescript-and-vitest) · [Run your first test](../packages/test/README.md) · [Vitest matchers](#vitest-matchers-and-failure-evidence)

Use the same version of `@reyamira/terma-test` and the `terma` executable.
If you override the native package with `TERMA_BINARY`, check `"$TERMA_BINARY" --version` after upgrading.

## Named session tools

If you already have an MCP connection to `terma mcp`, use `namedSessionRequest` to build `tools/call` parameters.
The helper does not open a connection, start a driver, or send the request.

```ts
import { namedSessionRequest, type NamedSessionPayload } from "@reyamira/terma-test"

const request = namedSessionRequest("get_screen", { name: "demo" })
const result = await client.callTool(request)
type Screen = NamedSessionPayload<"get_screen">
```

`NamedSessionTool` lists the available tools. `NamedSessionArguments<N>` and `NamedSessionRequest<N>` describe the arguments and the complete call parameters.
`NamedSessionPayload<N>` describes the successful value, not the MCP response envelope. Check for tool errors before reading structured content or text.
For a background video export, read the payload from the completed task. If arguments contain `bigint`, use a lossless JSON codec.

The Rust operation contract generates these types. For an isolated test process instead, use `Terma.make()` below.

## Launch And Interact

For an app with a `Ready` prompt and a `help` command, configure the viewport and evidence to keep on failure. Replace the executable path with your own.

```ts
import { Terma } from "@reyamira/terma-test"
import { expect } from "vitest"

await using terminal = await Terma.make({
  artifacts: {
    directory: ".terma-artifacts",
    onFailure: true,
    semantic: "redacted",
    includeTranscript: false,
    includeRecording: true,
  },
})
await using session = await terminal.launch({
  command: ["/absolute/path/to/my-terminal-app"],
  viewport: { cols: 100, rows: 30 },
  inheritEnv: false,
  env: { TERM: "xterm-256color", HOME: "/tmp/test-home" },
  record: "on-failure",
})

await session.screen.waitForText(/Ready/)
await session.keyboard.type("help")
await session.keyboard.press("Enter")

const text = await session.screen.text()
const frame = await session.screen.frame()
const logs = await session.logs.text()
const transcript = await session.transcript.ansi()

expect(text).toMatchSnapshot()
expect(frame).toMatchSnapshot()

const exit = await session.waitForExit({ timeoutMs: 5_000 })
expect(exit).toMatchObject({ reason: "exited", exit: { code: 0 } })
```

The client runs `terma driver` as a child process. Set `TERMA_BINARY` or pass an absolute `binaryPath` to `Terma.make()` to select a specific build.
The client uses generated driver types for its requests and results. `Terma.make()` still owns private sessions, not MCP connections.
When an `await using` scope ends, the client closes the session or driver for that scope.

## Stable Snapshots By Default

`session.screen.text()` and `session.screen.frame()` wait for a settled capture and reject deadline or output-closed fallback by default. A test that intentionally needs an intermediate frame can request it explicitly:

```ts
const capture = await session.screen.capture({ allowIncomplete: true })
console.log(capture.reason, capture.text, capture.frame)
```

## Keyboard Input

Keyboard presses are typed as the sequences Terma encodes exactly, such as `"Enter"`, `"ArrowDown"`, or `"Control+C"`. Use `session.keyboard.write(bytes)` when a test deliberately needs exact terminal bytes outside that supported key set.

## Mouse Input

Use zero-based cell coordinates within the session viewport:

```ts
await session.mouse.click(2, 3)
await session.mouse.click(4, 1, { button: "secondary" })
await session.mouse.move(5, 2)
await session.mouse.drag(0, 0, 4, 2, { steps: 2, paceMs: 0 })
```

Each method returns `Promise<void>` and sends one complete gesture.
Clicks use the primary button by default.
Moves send one motion event without a pressed button.
Drags use the primary button, with 10 steps and 8 milliseconds between events by default.
`steps` accepts integers from 1 through 1000.
`paceMs` accepts non-negative integer milliseconds.
The driver rejects drags when `(steps + 1) * paceMs` exceeds 30,000 milliseconds.
Coordinates and numeric options must be safe integers.
The client rejects values that JSON cannot preserve; Rust validates gesture ranges and viewport bounds.

The application must enable mouse reporting.
Moves require any-event tracking (DECSET 1003).
Drags require button-event tracking (DECSET 1002) or any-event tracking.
Unsupported gestures reject without sending a partial press.
A rejected gesture does not close the session.

## Semantic Actions And Conditions

Launch with `host: "opentui"` and connect an application provider advertising `semantic.snapshot`.
Actions also require `semantic.actions` and the requested action on the target node.
For `@reyamira/terma-opentui`, opt in with `actions: { focus: true, activate: { submit: submitForm } }`.
Focus requires a focusable control; activation requires an explicit handler.
Neither action sends a key or click.

```ts
import { expect } from "vitest"
import { extendTermaMatchers } from "@reyamira/terma-test/vitest"

extendTermaMatchers(expect)

await using session = await terminal.launch({
  command: ["my-tui"],
  host: "opentui",
})
const submit = session.getByRole("dialog", { name: "Profile" })
  .getByRole("button", { name: "Save Changes" })
const { element } = await submit.waitFor("enabled")
await submit.focus({ element })
await expect(submit).toHaveSemanticState("focused", { element })
await submit.click({ element })
```

Use `session.locator("submit")` for an exact control ID.
Use `session.getByRole(role, { name? }?)` or `session.getByLabel(name)` for role or accessible name discovery.
These methods return the exported `SemanticLocator` synchronously.
All locator forms support `click`, `focus`, `waitFor`, `assert`, and the Vitest matcher.

```ts
const save = session.locator("profile").getByRole("button", { name: "Save Changes" })
const email = session.getByLabel("Email")
await email.focus()
await save.waitFor("enabled")
await expect(save).toHaveSemanticState("enabled")
await save.click()
```

`getByRole` and `getByLabel` also chain from any `SemanticLocator`.
Each chained locator searches strict descendants of its resolved scope, not the scope itself.
Chains permit at most eight scopes, outermost first.
A missing scope means no matching descendant.
Unpositioned scopes must resolve uniquely.
Unpositioned actions and state conditions reject multiple targets before state or element filtering, including `absent` and `.not`.
Terma never uses state to choose between matches.

Role and name matching is exact and case-sensitive.
Both supplied fields must match node `role` and `label`, including the label fallback.
IDs, roles, and names each contain 1–256 UTF-8 bytes.
Each operation resolves fresh state; locators never cache element handles.
Role/name locators resolve their selector again; exact-ID locators keep their ID but resolve its current node.
Selector actions resolve a fresh snapshot, then dispatch one exact ID action guarded by its element.
This does not make name or role equality atomic if the same element changes after discovery.
The optional `element` guard also rejects replacement controls with the same ID.
It accepts nonnegative JavaScript safe integers and cannot accompany `absent`.
Actions return `{action, control, element}` with the resolved ID.
The locator methods preserve typed semantic receipts and element guard rules.
Operation options and their fields are optional; `filter` requires a nonempty predicate object:

| Locator method | Options | Result |
| --- | --- | --- |
| `submit.waitFor("enabled", options?)` | `{timeoutMs?, element?}` | `{control, state: "enabled", pane: 0, element}` |
| `submit.assert("focused", options?)` | `{deadlineMs?, element?}` | `{control, state: "focused", pane: 0, element}` |
| `submit.focus(options?)` | `{deadlineMs?, element?}` | `{action: "focus", control, element}` |
| `submit.click(options?)` | `{deadlineMs?, element?}` | `{action: "activate", control, element}` |
| `submit.count(options?)` | `{deadlineMs?}` | `Promise<number>` |
| `submit.all(options?)` | `{deadlineMs?}` | `Promise<SemanticLocator<string>[]>` |
| `submit.waitForCount(count, options?)` | `{timeoutMs?}` | `Promise<SemanticCountMatch>` |
| `submit.assertCount(count, options?)` | `{deadlineMs?}` | `Promise<SemanticCountMatch>` |
| `submit.nth(index)` | None | `SemanticLocator<SemanticSelector>` synchronously |
| `submit.first()` / `submit.last()` | None | `SemanticLocator<SemanticSelector>` synchronously |
| `submit.filter(options)` | `{name?, has?, hasNot?}` | `SemanticLocator<SemanticSelector>` synchronously |

`waitFor` and `assert` accept all six semantic states listed below.
Do not pass an `element` guard with `absent`.
`click` dispatches one opted-in semantic `activate` action.
It does not wait automatically, send mouse input, or replay the action.
The example above explicitly passes the receipt from `waitFor` as a guard.
After a timeout or disconnect, inspect state before another activation; the handler might have run.

The `session.semantic` methods accept an ID string or a `SemanticSelector` as `control`.
For example, `session.semantic.focus({ role: "textbox", name: "Email" })` focuses the matching textbox.
Use `within: [{ control: "profile" }]` to search inside an ID, or `within: [{ role: "dialog", name: "Profile" }]` to search inside a named dialog.
All semantic operations are asynchronous; locator creation is synchronous:

| Method | Options | Result |
| --- | --- | --- |
| `focus(control, options?)` | `{element?, deadlineMs?}` | `{action: "focus", control, element}` |
| `activate(control, options?)` | `{element?, deadlineMs?}` | `{action: "activate", control, element}` |
| `waitFor(control, state, options?)` | `{element?, timeoutMs?}` | `{control, state, pane: 0, element?}` |
| `assert(control, state, options?)` | `{element?, deadlineMs?}` | `{control, state, pane: 0, element?}` |
| `count(control, options?)` | `{deadlineMs?}` | `Promise<number>` |
| `all(control, options?)` | `{deadlineMs?}` | `Promise<SemanticItem[]>` |
| `waitForCount(target, count, options?)` | `{timeoutMs?}` | `Promise<SemanticCountMatch>` |
| `assertCount(target, count, options?)` | `{deadlineMs?}` | `Promise<SemanticCountMatch>` |

States are `available`, `absent`, `enabled`, `disabled`, `focused`, and `unfocused`.
`available` includes disabled controls; all states except `absent` require the control to exist.
`absent` requires a real provider snapshot without a match.
An ID locator returns `{control, state: "absent", pane: 0}`.
A role/name locator returns `{state: "absent", pane: 0}`, without `control` or `element`.
An unavailable provider's empty snapshot fallback cannot prove absence.
Other successful condition receipts include the resolved `control` and `element`.

`assert` checks once; its read deadline and action deadlines default to 1000 ms.
`waitFor` defaults to 5000 ms.
All limits accept integer milliseconds from 1 through 30000 and cover the complete operation.
The client rejects unsafe, fractional, or nonfinite numeric options locally with `RangeError`.
A timeout, invalid request, stale element, provider error, or session closure rejects.
Actions never retry automatically.
Named reads require daemon v15. Plain selector actions require v16; actions with any target or scope index require v17.
Named operations using `last`, `has`, or `hasNot` on any selector or scope require v18.
Exact-ID action compatibility stays unchanged. The TypeScript driver uses embedded sessions, not named-session daemons.
Collections, positions, and filters add no application socket messages or capabilities; its protocol remains v1.

Waits check state, subscribe, and check again before waiting.
A snapshot-only provider can satisfy the initial check.
Later changes require `semantic.events`; a late provider can establish readiness through a baseline event.
Subsequent semantic events trigger fresh snapshots without screen polling.
The promise resolves only when the condition matches, not when the subscription becomes ready.
Pending waits allow other requests and actions:

```ts
await Promise.all([
  session.semantic.waitFor("dialog", "absent"),
  session.semantic.activate("close"),
])
```

Stopping the session or shutting down the driver rejects pending waits.

The package exports `SemanticLocator`, `Semantic`, `SemanticSelector`, `SemanticScope`, `SemanticRelative`, `SemanticReadOptions`, `SemanticItem`,
`SemanticOptions`, `SemanticWaitOptions`, `SemanticState`, `SemanticMatch`, `SemanticCountMatch`, `SemanticAction`, and `SemanticActionResult`.
`SemanticMatch` preserves the requested state in its receipt type.

### Collections, Filters, And Positions

Find the Personal Account row without an alert, then activate its Edit button:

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

`filter({name?, has?, hasNot?})` synchronously creates an unpositioned role/name locator.
`name` matches the candidate's exact accessible name, not descendant text.
`has` requires one or more matching strict descendants; `hasNot` requires none.
Relative locators must belong to the same session.
Each filter runs inside its candidate in the same snapshot, excluding self, siblings, and ancestors.
All constraints use AND; chaining distinct predicates preserves earlier predicates.
Empty or malformed filters, cross-session locators, conflicting names, and repeated `has` or `hasNot` clauses fail.
Exact-ID and already positioned outer locators reject `filter`; filter first, then choose a position.
Relative locators retain their full selectors, including scopes, positions, and nested filters.
Inner scopes must resolve uniquely inside each candidate unless explicitly positioned.
Filters remain intact when a locator becomes a descendant scope.

```ts
const rows = session.getByRole("row")
const count = await rows.count()
await rows.waitForCount(3)
await rows.assertCount(3)
await expect(rows).toHaveCount(3)
const items = await session.semantic.all({ role: "row" })
const members = await rows.all()

// Live position: re-resolve the second row before each operation.
const secondDelete = rows.nth(1).getByLabel("Delete")
const { element } = await secondDelete.waitFor("enabled")
await secondDelete.click({ element })

// Snapshot membership: keep this ID, not its former position.
for (const member of members) {
  await expect(member).toHaveSemanticState("available")
}
```

`nth(index)`, `first()`, and `last()` explicitly select a position without reading state.
They synchronously create lazy locators, preserving earlier scopes and filters, and permit further discovery chaining.
They reject already positioned and exact-ID locators.
`first()` is equivalent to `nth(0)`.
`index` must be an integer from 0 through 4294967295; invalid values throw `RangeError`.
Direct role/name `SemanticSelector` and `SemanticScope` objects accept optional `index`, `last`, `has`, and `hasNot`.
`last: true` selects the final match and cannot accompany `index`; false is equivalent to omission.
`SemanticRelative` is a full selector or `{control: string}` alone.
Exact-ID scopes and relative IDs accept no modifiers.
Nulls and unknown fields are rejected.
Each selector permits eight `within` scopes; the full input permits 32 selector steps, including roots, scopes, and relative controls.
Each branch permits eight nested `has`/`hasNot` edges.

Positions use provider snapshot `nodes` array order, not tree traversal or visual order.
Role/name and descendant filters run before positions.
Disabled, focused, and element checks run after positions; a failed check never selects another node.
Reordering can change a positional locator's target.
An explicit `{element}` guard from an item or wait receipt rejects a different selected element.
Ambiguous unpositioned intermediate scopes remain errors.
A missing scope or out-of-range position means no match.
It can satisfy `absent`, but not a present-state condition; an element guard still rejects a missing target.
Actions and state conditions without positions stay strict.

`session.semantic.count(target, options?)` returns `Promise<number>`.
`session.semantic.all(target, options?)` returns `Promise<SemanticItem[]>`.
Each item contains only `{control: string, element: number, disabled: boolean, focused: boolean}`, without labels.
`target` accepts an exact ID string or a `SemanticSelector`.
Unpositioned final selectors can return many items in snapshot array order; ID and positioned targets yield zero or one.
Missing scopes and out-of-range positions return zero or `[]`.
A missing provider remains an error, never an empty result.

`locator.count(options?)` returns `Promise<number>`.
`locator.all(options?)` returns `Promise<SemanticLocator<string>[]>`, capturing membership from one snapshot.
Each returned locator follows an exact ID during later operations, not a position or cached element.
`all()` adds no implicit element guard, so an ID can resolve to a replacement.
For identity protection, pass an explicit element from `session.semantic.all` or a wait receipt.

`SemanticReadOptions` contains only optional `deadlineMs`, defaulting to 1000 ms within 1–30000 ms.
Each collection read takes one immediate fresh snapshot, without watching, polling, or actions.
Collection reads need only `semantic.snapshot`, not `semantic.events` or `semantic.actions`.
Use the state matcher on indexed or returned ID locators.

### Exact-Count Waits And Assertions

```ts
const rows = session.getByRole("row")
const match = await rows.waitForCount(3, { timeoutMs: 5000 })
await rows.assertCount(3, { deadlineMs: 1000 })
await session.semantic.waitForCount({ role: "dialog" }, 0)
await session.semantic.assertCount({ role: "row" }, 3)
```

Both methods return `Promise<SemanticCountMatch>` with only `{pane: 0, count: number}`.
They count every match, including disabled controls, using the same target, filter, position, and scope rules as collection reads.
`count` must be an integer from 0 through 4294967295; state and element options do not apply.
The client rejects invalid counts with `RangeError`.
`waitForCount` defaults to 5000 ms; `assertCount` defaults to a 1000 ms deadline, each within 1–30000 ms.

Assertions read once. Waits check, subscribe, and recheck, then read only after semantic events, without polling.
A snapshot-only provider can satisfy the initial check; pending waits require `semantic.events`.
A missing or disconnected provider cannot prove zero.
Timeouts report expected and last observed counts, without another snapshot read.

### Semantic Failure Diagnostics

Failures report expected and observed state or count, with the pane and target or failed 1-based scope when available.
Selection details show candidate counts for applicable role, name, `has`, `hasNot`, and position stages.
Ambiguity reports the match count.
To narrow a match, add a name, scope, or descendant filter; use a position only when order is intentional.
Wait errors use the last observation, without extra snapshot reads or polling.
New diagnostics omit label, role, and ID values, selector inputs, provider text, and raw snapshots.
See [failure diagnostics](semantic-protocol.md#failure-diagnostics) for details.
Error codes and successful receipt shapes remain unchanged.

## Vitest Matchers And Failure Evidence

Standard `toMatchSnapshot()` and `toMatchInlineSnapshot()` remain the simplest snapshot format because visible text is reviewable in source control. A screen-aware assertion writes configured artifacts on failure:

```ts
import { expect } from "vitest"
import { extendTermaMatchers } from "@reyamira/terma-test/vitest"

extendTermaMatchers(expect)

await expect(session).toHaveScreenText("Ready\n\nChoose an option")
await expect(session.screen.text()).resolves.toMatchInlineSnapshot()
```

`session.writeArtifacts(name)` and failing screen assertions can write `screen.txt`, `screen.json`, `screen.svg`, `logs.txt`, and `metadata.json`.
Environment variable values are redacted in metadata.
`transcript.ansi` and `recording.terma` are opt-in because terminal streams and typed input may contain secrets.
Treat all screen, log, and recording artifacts as sensitive, even when metadata is redacted.

### Choose Semantic Failure Evidence

Set `artifacts.semantic` on `Terma.make()` for automatic state and count matcher failures on sessions and locators:

| Mode | Evidence |
| --- | --- |
| `"redacted"` | One `semantic.json` in a fresh `semantic-state-*` or `semantic-count-*` directory per failure. |
| `"off"` | No automatic semantic evidence. |
| `"full"` (default when artifacts are enabled) | The existing screen, logs, metadata and opted-in streams. |

`onFailure: false` disables all automatic matcher evidence.
Redacted mode saves the expected state or count, `negated`, and available `observed` facts from the assertion.
For example, a count failure can produce `{"expected":3,"negated":false,"observed":{"kind":"count","count":2}}`.
A failed `.not` uses the matching receipt. Older drivers can omit `observed` on positive failures.
Redacted mode never writes a free-form error, selector, control ID, launch settings, or terminal content.
It skips screen, log, transcript, and recording reads even when capture options request them.
Use a separate artifact root for sensitive runs. Redaction does not remove earlier files.
Explicit `writeArtifacts()`, `withArtifactsOnFailure()`, screen matchers, and recording settings remain independent.

### Semantic Matchers

The semantic matcher checks immediately through `assert`, without waiting for a future state:

```ts
const submit = session.locator("submit")
await expect(submit).toHaveSemanticState("enabled", { deadlineMs: 1000 })
await expect(submit).not.toHaveSemanticState("disabled")
await expect(session).toHaveSemanticState("submit", "enabled")
await expect(session.semantic).not.toHaveSemanticState("submit", "disabled")
await expect(session).toHaveSemanticState({ role: "textbox", name: "Email" }, "focused")
```

The locator matcher accepts `await expect(submit).toHaveSemanticState(state, options?)`, including `.not`.
It uses immediate `assert` semantics, not an automatic wait.
Its optional options are `{element?: number, deadlineMs?: number}`, with the same limits as `session.semantic.assert`.
`.not` succeeds only on a genuine state mismatch.
Invalid requests, stale elements, and missing or failed providers remain errors, including with `.not`.
With an `element` guard, a missing control also fails the assertion, even under `.not`.
The client exposes assertion state mismatches as `TermaError` with code `SEMANTIC_MISMATCH`.
Malformed driver requests use `INVALID_REQUEST`; other operation errors use `REQUEST_FAILED`.
Valid unsigned values outside operation limits, empty IDs, and incompatible element guards are operation errors.
Unknown fields and negative or fractional unsigned values are malformed requests.
In full mode, failed state matches on `expect(session)` or a locator write artifacts named `semantic-state`.
The `session.semantic` matcher form does not write session artifacts.
When `.not` fails because the assertion succeeds, the matcher uses that successful receipt for its observed state or count.
It does not read another snapshot or include the receipt's control ID.
Semantic errors omit labels and snapshot contents; failure artifacts can still contain sensitive application data.

The async count matcher also checks immediately, without polling:

```ts
const rows = session.getByRole("row")
await expect(rows).toHaveCount(3, { deadlineMs: 1000 })
await expect(rows).not.toHaveCount(0)
await expect(session).toHaveCount({ role: "row" }, 3)
await expect(session.semantic).toHaveCount({ role: "dialog" }, 0)
```

Locator forms take `count, options?`; session and semantic namespace forms take `target, count, options?`.
Options contain only optional `deadlineMs`.
Only genuine count mismatches use `SEMANTIC_MISMATCH` and can satisfy `.not`.
Invalid requests, ambiguous scopes, provider failures, and timeouts remain errors under `.not`.
Session and locator forms preserve configured failure artifacts; the semantic namespace form does not write session artifacts.
Artifacts can contain sensitive application data, even when errors omit labels and snapshot contents.

Wrap ordinary snapshot assertions when evidence should be saved on any thrown assertion:

```ts
await session.withArtifactsOnFailure("settings-snapshot", async () => {
  await expect(session.screen.text()).resolves.toMatchSnapshot()
})
```

## Recordings And Resize

Enable a recording with `record: true` or `record: "on-failure"`; a test may explicitly save it before disposing the session:

```ts
await session.resize({ cols: 120, rows: 40 })
await session.saveRecording("artifacts/navigation.terma")
```

For structured pointer capture, launch with both `record` and `recordPointer: true`:

```ts
await using session = await terminal.launch({
  command: ["/absolute/path/to/my-terminal-app"],
  record: true,
  recordPointer: true,
})
await session.mouse.click(2, 3)
await session.saveRecording("artifacts/pointer.terma")
```

`recordPointer: true` selects recording format v2 and requires a recording path or temporary recording.
Without this option, recordings keep format v1.
