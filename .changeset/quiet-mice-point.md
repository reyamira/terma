---
"@terma/test": minor
---

Add `session.mouse.click()`, `session.mouse.move()`, and `session.mouse.drag()` for mode-aware mouse input with zero-based cell coordinates. Reject numeric values that JSON cannot preserve before sending a gesture.

Add the launch option `recordPointer: true` for structured pointer capture in v2 recordings. Existing recordings stay on v1 by default.
