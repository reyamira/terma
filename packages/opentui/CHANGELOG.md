# @reyamira/terma-opentui

History through 0.6.0 comes from `@kitlangton/terminal-control-opentui`.

## 0.7.1

### Patch Changes

- Install the CLI, TypeScript client, and OpenTUI adapter from npm using the updated package guides. This patch adds GitHub Actions provenance to the npm packages and does not change the terminal API.

## 0.7.0

### Minor Changes

- 7c8e628: Support OpenTUI 0.9.17 and later 0.9 releases alongside the existing 0.4 range. Update PNG rendering and verify terminal matchers with Vitest 5.
- 9b705dc: Let applications opt in to semantic focus and register activation handlers by exact control ID. Advertise available actions in snapshots and reject stale element handles. Existing providers remain read-only by default.
- a49e139: Describe visible controls and containers with `semantics` metadata. Find a control by its role or accessible name with `getByRole` or `getByLabel`. Chain locators to search within a specific container. Use a matching Terma driver for selector actions, waits, and assertions.
- 039dad3: Add opt-in semantic event subscriptions through `provideTerma`. Detect changes after OpenTUI renders, send a baseline for each watch, and stop observation when watching ends or the connection closes. Add `Provider.notify()` for application signals such as `completed` and `opened`. Keep event messages limited to fixed change names and combine repeated signals under socket backpressure.
- d0d732c: Support semantic subscriptions for an exact control ID. Pass an optional second argument to `notify`, such as `notify("completed", "submit")`, to identify the control. Unfiltered subscriptions and older hosts still receive the same change names.

### Patch Changes

- eb9187d: Use a control's effective disabled state in semantic snapshots and change notifications. If a parent is disabled, semantic waits and assertions now agree with action checks.
- 42e923a: Configure `artifacts.semantic` to save redacted assertion facts or disable automatic semantic evidence. State and action deadlines now use the same client-side bounds as collection reads. The OpenTUI provider drops queued work on closure and releases each watch once.

## 0.6.0

### Minor Changes

- 5a0a277: Create a private application semantic socket for commands launched with the OpenTUI host profile and add `show --format semantic` for optional application-provided UI snapshots.
