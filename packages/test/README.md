# @reyamira/terma-test

Control terminal applications from TypeScript tests with keyboard input, stable screen snapshots, semantic controls, and failure evidence.

For the 0.7.0 preview, [install from source](../../docs/install.md#typescript-and-vitest).
After publication, use `npm install -D @reyamira/terma-test vitest`. The client selects the native executable for macOS or GNU/Linux on arm64 and x64.

## First Test

Save this as `terminal.test.ts`, then run `bunx vitest run terminal.test.ts`.
This POSIX shell reads a number and displays the next value.

```ts
import { expect, test } from "vitest"
import { Terma } from "@reyamira/terma-test"

test("updates a value after keyboard input", async () => {
  await using terminal = await Terma.make()
  await using session = await terminal.launch({
    command: [
      "sh",
      "-c",
      "printf 'Value: '; while IFS= read -r value; do printf '\\nUpdated value: %s\\n' \"$((value + 1))\"; done",
    ],
  })

  await session.screen.waitForText("Value:")
  await session.keyboard.type("41")
  await session.keyboard.press("Enter")
  await session.screen.waitForText("Updated value: 42")
  expect(await session.screen.text()).toContain("Updated value: 42")
})
```

The client checks `binaryPath` first, then `TERMA_BINARY`, then a matching installed native package.
Sessions and the driver close automatically when their `await using` scopes end.

## Screen Snapshots

Use these examples inside a test with a `terminal` created by `Terma.make()`.
Visible screen text and frames provide stable snapshot surfaces:

```ts
await using session = await terminal.launch({ command: ["my-tui"] })
await session.screen.waitForText("Ready")
expect(await session.screen.text()).toMatchSnapshot()
```

For line-oriented output, use `session.logs.text()`; for exact ANSI/VT bytes, use `session.transcript.ansi()`.

## Semantic Controls

For an application with a [semantic provider](../opentui/README.md), launch with `host: "opentui"`:

```ts
import { expect } from "vitest"
import { extendTermaMatchers } from "@reyamira/terma-test/vitest"

extendTermaMatchers(expect)
await using session = await terminal.launch({ command: ["my-tui"], host: "opentui" })
const submit = session.getByRole("dialog", { name: "Profile" })
  .getByRole("button", { name: "Save Changes" })
const { element } = await submit.waitFor("enabled")
await submit.focus({ element })
await expect(submit).toHaveSemanticState("focused", { element })
await submit.click({ element })
```

The application must provide `semantic.snapshot` and opt in to `semantic.actions` for supported actions.
`session.locator("submit")` selects an exact ID.
`session.getByRole(role, { name? }?)` and `session.getByLabel(name)` select role or accessible name.
All return the exported `SemanticLocator` synchronously and support the same methods and matcher.

```ts
const save = session.locator("profile").getByRole("button", { name: "Save Changes" })
await session.getByLabel("Email").focus()
await expect(save).toHaveSemanticState("enabled")
await save.click()
```

Role and name match node `role` and `label` exactly and case-sensitively, including label fallbacks.
Both fields must match when supplied.
IDs, roles, and names each contain 1–256 UTF-8 bytes.
Chain `getByRole` or `getByLabel` from any locator to search strict descendants of its resolved scope.
At most eight scopes are allowed, outermost first.
A missing scope means no matching descendant; unpositioned scopes must resolve uniquely.
Unpositioned actions and state conditions reject multiple targets before state or element filtering, including `absent` and `.not`.
Every operation resolves fresh state without cached element handles.
Role/name locators resolve selectors again; exact-ID locators keep their ID and resolve its current node.

| Locator method | Optional options |
| --- | --- |
| `submit.waitFor("enabled", options?)` | `{timeoutMs?, element?}` |
| `submit.assert("focused", options?)` | `{deadlineMs?, element?}` |
| `submit.focus(options?)` | `{deadlineMs?, element?}` |
| `submit.click(options?)` | `{deadlineMs?, element?}` |
| `submit.count(options?)` | `{deadlineMs?}` |
| `submit.all(options?)` | `{deadlineMs?}` |
| `submit.waitForCount(count, options?)` | `{timeoutMs?}` |
| `submit.assertCount(count, options?)` | `{deadlineMs?}` |
| `submit.nth(index)` | None; synchronous locator creation |
| `submit.first()` / `submit.last()` | None; synchronous locator creation |
| `submit.filter(options)` | `{name?, has?, hasNot?}`; synchronous locator creation |

Operation options and their fields are optional; `filter` requires a nonempty predicate object.
Locator methods return typed condition and action receipts.
An `element` guard rejects a replacement control with the same ID and cannot accompany `absent`.
The example explicitly guards `click` with the receipt from `waitFor`.
`click` dispatches one opted-in semantic `activate`; it never waits automatically, sends mouse input, or replays.
Role/name actions use a fresh snapshot, then one exact ID action guarded by its element.
The guard rejects replacements, but does not make name or role equality atomic after the snapshot.
Conditions support `available`, `absent`, `enabled`, `disabled`, `focused`, and `unfocused`.
`absent` requires a real provider snapshot; an unavailable provider cannot prove absence.
ID absence returns `{control, state: "absent", pane: 0}`.
Role/name absence returns `{state: "absent", pane: 0}`, without `control` or `element`.
All other successful matches include the resolved ID and element.
`waitFor` uses semantic events, not screen polling, and permits overlapping actions.
Its timeout defaults to 5000 ms; immediate `assert`, actions, and semantic matchers default to a 1000 ms deadline.
Both limits accept 1–30000 ms.
Use `await expect(submit).toHaveSemanticState("enabled", options?)` or `.not` for immediate `assert` semantics.
Matcher options are optional `{deadlineMs?, element?}`.
Matchers also accept `session` or `session.semantic`; `.not` negates only genuine state mismatches.
Invalid guards, invalid requests, stale elements, and provider errors throw, including under `.not`.
Set `artifacts: { directory: ".terma-artifacts", semantic: "redacted" }` to save only semantic assertion facts.
Each failed session or locator matcher gets a fresh directory containing `semantic.json`, without terminal or launch data.
Use `semantic: "off"` to skip these files. The default `"full"` mode captures the screen and logs.
These options do not change explicit artifacts, screen matchers, or recording.
Failure diagnostics report expected and observed state or count, with pane and selection details when available.
They identify the target or failed 1-based scope and show candidate counts for applicable selection stages.
Wait errors use the last observation, without extra snapshot reads or polling.
Failed `.not` uses the successful assertion receipt, without another read or control ID disclosure.
Diagnostics omit label, role, and ID values, selector inputs, provider text, and raw snapshots.
Configured failure artifacts remain sensitive.
See [failure diagnostics](../../docs/semantic-protocol.md#failure-diagnostics) for ambiguity and narrowing guidance.

## Collections, Filters, And Positions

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

`filter({name?, has?, hasNot?})` requires an unpositioned role/name locator.
`name` matches the candidate's exact accessible name.
`has` requires at least one matching strict descendant; `hasNot` requires none.
Relative locators must belong to the same session and run inside each candidate in the same snapshot.
They never match self, siblings, or ancestors.
All constraints use AND; distinct predicates can chain.
Empty, malformed, cross-session, conflicting-name, and repeated `has` or `hasNot` clauses fail.
Exact-ID and already positioned outer locators reject filters; filter before choosing a position.
Nested selectors retain scopes, positions, and filters when used as relative locators or descendant scopes.
Inner scopes must resolve uniquely inside each candidate unless explicitly positioned.

```ts
const rows = session.getByRole("row")
const count = await rows.count()
await rows.waitForCount(3)
await rows.assertCount(3)
await expect(rows).toHaveCount(3)
const members = await rows.all()
const items = await session.semantic.all({ role: "row" })

const secondDelete = rows.nth(1).getByLabel("Delete")
const { element } = await secondDelete.waitFor("enabled")
await secondDelete.click({ element })
for (const member of members) {
  await expect(member).toHaveSemanticState("available")
}
```

`nth(index)`, `first()`, and `last()` return `SemanticLocator<SemanticSelector>` synchronously, without reading state.
They preserve earlier scopes and filters and support further discovery chaining.
They reject already positioned and exact-ID locators.
`first()` is equivalent to `nth(0)`.
`index` must be an integer from 0 through 4294967295; invalid values throw `RangeError`.
Role/name `SemanticSelector` and `SemanticScope` objects also accept `index`, `last`, `has`, and `hasNot`.
`last: true` selects the final match and cannot accompany `index`; false is equivalent to omission.
`SemanticRelative` is a full selector or `{control: string}` alone.
Exact-ID scopes and relative IDs accept no modifiers; nulls and unknown fields are rejected.
Each selector permits eight `within` scopes; the full input permits 32 steps, including roots, scopes, and relative controls.
Each branch permits eight nested `has`/`hasNot` edges.
Positions are explicit opt-in; actions and state conditions without positions stay strict.

Positions use provider snapshot `nodes` array order, not tree traversal or screen position.
Role/name and descendant filters run before positions; disabled, focused, and element checks run after positions.
Those checks never select another node.
A missing scope or out-of-range position means no match; ambiguous unpositioned scopes remain errors.
An empty match can satisfy `absent`, but an element guard rejects a missing target.
Reordering can change a positional target; pass an explicit `{element}` from an item or wait receipt to guard identity.

`session.semantic.count(target, options?)` returns `Promise<number>`.
`session.semantic.all(target, options?)` returns `Promise<SemanticItem[]>`.
Targets accept an ID string or `SemanticSelector`.
Items contain only `{control: string, element: number, disabled: boolean, focused: boolean}`, without labels.
Unpositioned final selectors can return many items in snapshot array order; ID and positioned targets yield zero or one.
Missing scopes and out-of-range positions return zero or `[]`; a missing provider remains an error.

`locator.count(options?)` returns `Promise<number>`.
`locator.all(options?)` returns `Promise<SemanticLocator<string>[]>` for snapshot membership, not live positions.
Returned locators resolve live exact IDs and add no implicit element guard.
An ID can resolve to a replacement; pass an explicit item or wait receipt's `element` to reject it.
Read options use `SemanticReadOptions`, containing only optional `deadlineMs`, defaulting to 1000 ms within 1–30000 ms.
Each read takes one immediate fresh snapshot, without watching, polling, or actions.
The state matcher works with indexed and returned ID locators.

## Exact-Count Checks

```ts
const rows = session.getByRole("row")
await rows.waitForCount(3, { timeoutMs: 5000 })
await rows.assertCount(3, { deadlineMs: 1000 })
await session.semantic.waitForCount({ role: "dialog" }, 0)
await session.semantic.assertCount({ role: "row" }, 3)
await expect(rows).toHaveCount(3, { deadlineMs: 1000 })
await expect(rows).not.toHaveCount(0)
await expect(session).toHaveCount({ role: "row" }, 3)
await expect(session.semantic).toHaveCount({ role: "dialog" }, 0)
```

`waitForCount` and `assertCount` return `Promise<SemanticCountMatch>` with only `{pane: 0, count: number}`.
Namespace forms take `target, count, options?`; locator forms take `count, options?`.
They count every match, including disabled controls, using the collection target, filter, position, and scope rules.
`count` must be an integer from 0 through 4294967295; invalid counts throw `RangeError`.
No state or element option applies.

Assertions and async `toHaveCount` read once; they do not wait for future changes.
Waits check, subscribe, and recheck, then read only after semantic events, without polling.
A snapshot-only provider can satisfy the initial check; pending waits require `semantic.events`.
A missing or disconnected provider cannot prove zero.
Waits default to 5000 ms; assertions and matchers default to 1000 ms, each within 1–30000 ms.
Use `{timeoutMs?}` for waits or `{deadlineMs?}` for assertions and matchers.
Timeouts report expected and last observed counts.

Only genuine count mismatches use `SEMANTIC_MISMATCH` and can satisfy `.not`.
Invalid requests, ambiguous scopes, provider failures, and timeouts remain errors under `.not`.
Session and locator matcher forms preserve configured failure artifacts; semantic namespace forms do not write session artifacts.
Errors omit labels and snapshot contents, but artifacts remain sensitive.

Named reads require daemon v15. Plain selector actions require v16; any target or scope index requires v17 for actions.
Named operations using `last`, `has`, or `hasNot` on any selector or scope require v18.
The TypeScript driver uses embedded sessions, not named daemons.
Collections, positions, and filters use application socket protocol v1 without additional capabilities.

Artifact and recording configuration is opt-in because terminal output and input may contain secrets.
See the [TypeScript client guide](../../docs/typescript-client.md) for the complete workflow.
