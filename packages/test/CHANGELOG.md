# @reyamira/terma-test

History through 0.6.0 comes from `@kitlangton/terminal-control`.

## 0.7.1

### Patch Changes

- Install the CLI, TypeScript client, and OpenTUI adapter from npm using the updated package guides. This patch adds GitHub Actions provenance to the npm packages and does not change the terminal API.

## 0.7.0

### Minor Changes

- 1180a92: Add deterministic tape playback, structured mouse recordings and pointer rendering, plus bounded fixture actions and viewport-safe mouse input.
  
  Use the independent Terma package names, client API, binary, and runtime environment variables.
- b94a2c2: Build typed named-session tool calls with `namedSessionRequest` for an existing MCP connection. The generated types cover arguments and successful results without changing the embedded test driver.
- 0f01258: Add `session.mouse.click()`, `session.mouse.move()`, and `session.mouse.drag()` for mode-aware mouse input with zero-based cell coordinates. Reject numeric values that JSON cannot preserve before sending a gesture.
  
  Add the launch option `recordPointer: true` for structured pointer capture in v2 recordings. Existing recordings stay on v1 by default.
- 42e923a: Configure `artifacts.semantic` to save redacted assertion facts or disable automatic semantic evidence. State and action deadlines now use the same client-side bounds as collection reads. The OpenTUI provider drops queued work on closure and releases each watch once.
- 85b1ceb: Use `count()` and `all()` to inspect repeated controls. Use `nth(index)` to select a zero-based match in provider order, including inside nested locators. These operations require a matching Terma driver.
- 78faf98: Wait for an exact collection size with `waitForCount` using semantic events instead of polling. Check the current size with `assertCount` or the Vitest `toHaveCount` matcher. Count conditions require a matching Terma driver.
- a49e139: Describe visible controls and containers with `semantics` metadata. Find a control by its role or accessible name with `getByRole` or `getByLabel`. Chain locators to search within a specific container. Use a matching Terma driver for selector actions, waits, and assertions.
- 953bb08: Find a row by its accessible name or by controls it contains with `filter({ name, has, hasNot })`. Use `first()` or `last()` to choose a live position in the filtered results. Use a matching Terma driver for descendant filters and last-position selection.
- 6a31ebc: Use `session.semantic` to focus or activate a control, wait for its state, and check it once. The Vitest adapter adds `toHaveSemanticState` with support for negation and configured failure artifacts. Use a matching Terma driver and an application with semantic support.
  
  Bind a reusable control ID with `session.locator("submit")`. Call `focus`, `click`, `waitFor`, or `assert` on the locator, or pass it directly to Vitest's `expect`.

### Patch Changes

- 7c8e628: Support OpenTUI 0.9.17 and later 0.9 releases alongside the existing 0.4 range. Update PNG rendering and verify terminal matchers with Vitest 5.
- 0bcf11f: Use generated protocol v1 types for embedded test sessions. Keep the existing testing API and isolate test sessions from named CLI and MCP sessions.
- a86c182: Reject duplicate marker names before they make a recording ambiguous. When no replay time is specified, render the pointer at the final recorded event instead of treating it as expired.
- 4241a6e: Explain semantic assertion failures and wait timeouts with the observed state or count and the selector step that narrowed the results. Failed negated Vitest matchers report the actual result without another read. Diagnostics omit accessible names and control IDs.

## 0.6.0

### Minor Changes

- 5a0a277: Create a private application semantic socket for commands launched with the OpenTUI host profile and add `show --format semantic` for optional application-provided UI snapshots.

## 0.5.0

### Minor Changes

- cc0be0e: Add persistent, reattachable workspaces with named windows, reorderable tabs, movable split panes, pane
  zoom, a command palette, and workspace-wide pane IDs that remain stable for the workspace lifetime.
  Agents can inspect and control hidden windows and panes through typed CLI and MCP operations, capture
  pane/window/workspace PNGs, record the composed workspace, and discover their current pane context.

### Patch Changes

- 033f0d7: Replace the terminal state engine with Ghostty for accurate reflow, Unicode, attributes, and PTY responses.

## 0.4.1

### Patch Changes

- 1d41583: Update package README: remove stale pre-publication phrasing and point to the full client documentation in the repository docs.
- c1d37db: Make MCP screen reads and interactions return immediately by default, preventing animated terminal output from delaying control requests until the capture deadline.

## 0.4.0

### Minor Changes

- 797b975: Add `termctrl run` for visible foreground sessions, including optional names inferred from the executable basename, and add `termctrl mcp` for structured agent control through the official Rust MCP SDK.

## 0.3.1

### Patch Changes

- Refresh dependencies and make retained-output byte-limit checks overflow-safe.

## 0.3.0

### Minor Changes

- 43acebe: Add an optional `termctrl video --footer` overlay for polished terminal recordings, and reorganize the README around agent-first terminal-control usage.

## 0.2.0

### Minor Changes

- Add marker-based recording inspection and video edit plans for polished terminal demos.
