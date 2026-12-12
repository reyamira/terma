# @terma/test

Typed terminal application control and testing client for `terma driver`, with stable screen snapshots, keyboard interaction, readable logs, recordings, and opt-in failure evidence.

Install the package alongside Vitest:

```bash
bun add -d @terma/test vitest
```

The matching native `terma` binary is installed automatically on macOS or GNU/Linux on arm64 or x64:

```ts
import { Terma } from "@terma/test"

await using terminal = await Terma.make()
```

For custom builds, the runtime resolves `binaryPath` first, then `TERMA_BINARY`, then the installed native package.

Visible screen text and frames are stable snapshot surfaces:

```ts
await using session = await terminal.launch({ command: ["my-tui"] })
await session.screen.waitForText("Ready")
expect(await session.screen.text()).toMatchSnapshot()
```

For line-oriented output, use `session.logs.text()`; for exact ANSI/VT bytes, use `session.transcript.ansi()`.

For a cooperating semantic provider, launch with `host: "opentui"`:

```ts
import { expect } from "vitest"
import { extendTermaMatchers } from "@terma/test/vitest"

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
`session.locator("submit")` still selects an exact ID.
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
Chain `getByRole` or `getByLabel` from any locator to search strict descendants of its uniquely resolved scope.
At most eight scopes are allowed, outermost first.
A missing scope means no matching descendant.
Ambiguous scopes or multiple targets fail before state or element filtering, including `absent` and `.not`.
Every operation resolves fresh state; locators never cache element handles or resolved IDs.

| Locator method | Optional options |
| --- | --- |
| `submit.waitFor("enabled", options?)` | `{timeoutMs?, element?}` |
| `submit.assert("focused", options?)` | `{deadlineMs?, element?}` |
| `submit.focus(options?)` | `{deadlineMs?, element?}` |
| `submit.click(options?)` | `{deadlineMs?, element?}` |

All options and their fields are optional.
Locator methods preserve typed condition and action receipts and existing guard rules.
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
Failed positive or negated state matches on a locator or `session` write configured Session failure artifacts named `semantic-state`.

Artifact and recording configuration is opt-in because terminal output and input may contain secrets.
See `docs/typescript-client.md` in the source checkout for the complete workflow.
