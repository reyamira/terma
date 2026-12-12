---
"@terma/test": minor
---

Use `session.semantic` to focus or activate a control, wait for its state, and check it once. The Vitest adapter adds `toHaveSemanticState` with support for negation and configured failure artifacts. Use a matching Terma driver and an application with semantic support.

Bind a reusable control ID with `session.locator("submit")`. Call `focus`, `click`, `waitFor`, or `assert` on the locator, or pass it directly to Vitest's `expect`.
