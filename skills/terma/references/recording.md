# Recording and evidence

Save evidence only when the task requires it. Get authorization before sharing terminal data.
Recordings include input and output, including secrets that never appeared on screen.
Screens, logs, argv, transcripts, and failure artifacts can also expose private data.

## Choose the smallest artifact

- For a current visible screen, use `show` or MCP `get_screen` without saving files.
- For a requested saved frame, use `terma save app --format txt --format png --out captures/current`.
- MCP `save_screen` saves a PNG; choose the same target used for inspection.
- For a repeatable interaction, review a `.tape` source before `terma play FILE.tape`.
- For a retained timeline or video, enable recording explicitly at launch.

Tapes execute local commands. They are programs, not passive recordings.
See [tape scripting](https://github.com/reyamira/terma/blob/main/docs/tape-scripting.md) for syntax and lifecycle rules.

## Record an owned session

Choose a new recording path; restarting with an existing path replaces its recording.
Add `--record captures/run.terma` to CLI `start`, or `record` to MCP `start_session`, before the interaction.
Add markers while recording with `terma mark app ready` or MCP `mark_recording {"name":"app","marker":"ready"}`.
Stop only the session you own after verification, unless the user wants it retained.

Inspect markers with `terma markers captures/run.terma` or MCP `list_markers {"input":"captures/run.terma"}`.
Export with `terma video captures/run.terma --out captures/run.mp4` or MCP `export_video`.
Video export requires `ffmpeg`. Preserve readable timing; use an explicit edit plan when changing it.

Pointer capture requires `--record-pointer` at launch, or MCP `recordPointer: true`, together with a recording path.
It applies to direct named sessions, not composed workspaces.
Render captured pointers with `--pointer`, or `--pointer=persistent` for long holds. Rendering cannot add missing pointer evidence.

See [recording and export options](https://github.com/reyamira/terma/blob/main/docs/sessions.md#record-and-export-video) for edits and pointer rendering.
See [MCP export tasks](https://github.com/reyamira/terma/blob/main/docs/mcp.md#mcp-video-export-tasks) for background task ownership and results.
