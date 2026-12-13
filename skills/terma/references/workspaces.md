# Workspaces

Use a workspace when a human and an agent need the same live terminal apps.
For a new detached app without human attachment, use `start` or `start_session` instead.

## Existing or attached workspace

Discover the workspace name with `terma list` or MCP `list_sessions`.
Discover windows before panes:

```bash
terma windows workspace --json
terma panes workspace --window main --json
```

Replace `workspace` and `main` with discovered names. Read with the returned stable pane ID:

```bash
terma show workspace --pane ID
```

Keep that same `--pane ID` on input and waits. Use either `--window NAME` or `--pane ID`, never both.
Window names match exactly. Numeric window indexes shift; pane IDs remain stable across moves.
Inside a pane, `terma current --json` resolves its current workspace, window, and pane.
Do not infer identity from a title, screen position, or launch-time window ID.

MCP provides `get_workspace_context`, `list_windows`, and `list_panes` for discovery.
Use explicit `pane` targets on `get_screen`, `interact`, and `wait_for_text`.
Targeted reads, input, and waits do not change the human's selection.
Use workspace tools rather than typing human prefix shortcuts into an app.

## New workspace and human attachment

In a human terminal, `terma run pair -- sh` creates and attaches a workspace when absent.
`terma run pair` reattaches when it already exists; it is not a guaranteed fresh launch.
`terma attach pair` requires an existing workspace. MCP launch tools cannot create workspaces.

The human can detach with `Ctrl-b`, then `d`. Closing the attached terminal also detaches without killing panes.
Only one human terminal can attach at a time. Agent controls also work while detached.
Resize the attached terminal, not the workspace with `terma resize`.

## Ownership

Do not move focus, select a window, zoom, rearrange, or close panes unless the task requires it and the user authorizes it.
Do not stop a workspace to clean up a connection. A workspace can contain unrelated processes and unsaved work.
Before an authorized replacement, preserve work in every affected pane.

See the [canonical workspace guide](https://github.com/reyamira/terma/blob/main/docs/sessions.md#enter-a-shared-workspace) for layout commands and human shortcuts.
