---
"@terma/darwin-arm64": minor
"@terma/darwin-x64": minor
"@terma/linux-arm64-gnu": minor
"@terma/linux-x64-gnu": minor
---

`terma mcp` now includes `start_session` and `restart_session` by default. Remove `--allow-launch` from existing client configurations. Connect only trusted clients: they can run commands as the server user.

Use `mark_recording` to add a named marker to a live recording. Use `list_markers` to read marker names and timestamps from a local recording.
