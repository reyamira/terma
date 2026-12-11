---
"@terma/opentui": minor
---

Add opt-in semantic event subscriptions through `provideTerma`. Detect changes after OpenTUI renders, send a baseline for each watch, and stop observation when watching ends or the connection closes. Add `Provider.notify()` for application signals such as `completed` and `opened`. Keep event messages limited to fixed change names and combine repeated signals under socket backpressure.
