# TypeScript Client

The local `@terma/test` package exposes `terma driver` as isolated typed test sessions.
The fork's package names do not imply npm publication.

Build this checkout with Rust 1.93 or newer, Zig 0.15.2, Bun 1.4.5, and Node 26.4 or newer with npm 11:

```bash
cargo install --path . --locked
bun install --frozen-lockfile
bun run build:npm
```

Add this checkout's `packages/test` directory as a local dependency in the consumer and install Vitest there.
Set `TERMA_BINARY` to the absolute path of the installed `terma` executable.
Native package manifests cover macOS and GNU/Linux on arm64 and x64; do not assume registry binaries are available.

## Launch And Interact

```ts
import { Terma } from "@terma/test"

await using terminal = await Terma.make({
  artifacts: {
    directory: ".terma-artifacts",
    onFailure: true,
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

When using `cargo build --release` from this checkout, pass `binaryPath: "./target/release/terma"` or set `TERMA_BINARY`.
Resolve this path from the consumer's working directory.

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
For `@terma/opentui`, opt in with `actions: { focus: true, activate: { submit: submitForm } }`.
Focus requires a focusable control; activation requires an explicit handler.
Neither action sends a key or click.

```ts
import { expect } from "vitest"
import { extendTermaMatchers } from "@terma/test/vitest"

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
Each chained locator searches strict descendants of its uniquely resolved scope, not the scope itself.
Chains permit at most eight scopes, outermost first.
A missing scope means no matching descendant.
Ambiguous scopes or multiple target matches fail before state or element filtering, including `absent` and `.not`.
Terma never uses state to choose between matches.

Role and name matching is exact and case-sensitive.
Both supplied fields must match node `role` and `label`, including the label fallback.
IDs, roles, and names each contain 1–256 UTF-8 bytes.
Each operation resolves fresh state; locators never cache element handles or resolved IDs.
Selector actions resolve a fresh snapshot, then dispatch one exact ID action guarded by its element.
This does not make name or role equality atomic if the same element changes after discovery.
The optional `element` guard also rejects replacement controls with the same ID.
It accepts nonnegative JavaScript safe integers and cannot accompany `absent`.
Actions return `{action, control, element}` with the resolved ID.
The locator methods preserve typed semantic receipts and element guard rules.
All options and their fields are optional:

| Locator method | Options | Result |
| --- | --- | --- |
| `submit.waitFor("enabled", options?)` | `{timeoutMs?, element?}` | `{control, state: "enabled", pane: 0, element}` |
| `submit.assert("focused", options?)` | `{deadlineMs?, element?}` | `{control, state: "focused", pane: 0, element}` |
| `submit.focus(options?)` | `{deadlineMs?, element?}` | `{action: "focus", control, element}` |
| `submit.click(options?)` | `{deadlineMs?, element?}` | `{action: "activate", control, element}` |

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
Named-session selector actions require daemon v16; selector waits and assertions reuse v15 snapshot support.
The TypeScript driver uses embedded sessions rather than named-session daemons.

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

The package exports `SemanticLocator`, `Semantic`, `SemanticOptions`, `SemanticWaitOptions`, `SemanticState`, `SemanticMatch`, `SemanticAction`, and `SemanticActionResult`.
`SemanticMatch` preserves the requested state in its receipt type.

## Vitest Matchers And Failure Evidence

Standard `toMatchSnapshot()` and `toMatchInlineSnapshot()` remain the simplest snapshot format because visible text is reviewable in source control. A screen-aware assertion writes configured artifacts on failure:

```ts
import { expect } from "vitest"
import { extendTermaMatchers } from "@terma/test/vitest"

extendTermaMatchers(expect)

await expect(session).toHaveScreenText("Ready\n\nChoose an option")
await expect(session.screen.text()).resolves.toMatchInlineSnapshot()
```

`session.writeArtifacts(name)` and failing screen assertions can write `screen.txt`, `screen.json`, `screen.svg`, `logs.txt`, and `metadata.json`.
Environment variable values are redacted in metadata.
`transcript.ansi` and `recording.terma` are opt-in because terminal streams and typed input may contain secrets.
Treat all screen, log, and recording artifacts as sensitive, even when metadata is redacted.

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
Failed positive or negated state matches on `expect(session)` or a locator write configured Session failure artifacts named `semantic-state`.
The `session.semantic` matcher form does not write session artifacts.
Semantic errors omit labels and snapshot contents; failure artifacts can still contain sensitive application data.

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
