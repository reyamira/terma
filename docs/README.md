# Terma guides

[Install or upgrade](install.md) · [Try the picker](../README.md#try-a-task) · [For agents](../README.md#for-agents) · [CLI skill](../skills/terma/SKILL.md)

Choose an interface based on how you want to control the session:

| You want to… | Use |
| --- | --- |
| Give an agent access to an app you started | [MCP server](../README.md#connect-over-mcp) |
| Let the agent launch and operate the app | [MCP launch](mcp.md#launch-and-restart-sessions) or [CLI and agent skill](../README.md#use-the-cli-skill) |
| Watch or take over from your keyboard | [Shared workspace](sessions.md#enter-a-shared-workspace) |
| Test an app in isolation | [TypeScript and Vitest](typescript-client.md) |

CLI commands and MCP tools share named-session operations.
Connection handles, stream delivery, cancellation, and background task management remain transport-specific.

## Operate an application

- **Read the screen.** Use [a one-off command](sessions.md#read-a-screen) for a single frame or [a live session](sessions.md#drive-a-live-session) to send input. Use `interact --wait-for` to send, wait, and read. Use `show` for full-screen apps and [`logs`](sessions.md#read-retained-scrollback) for scrolling output.
- **Share control.** [Attach to a workspace](sessions.md#enter-a-shared-workspace) to watch the agent. Target a stable pane ID to work without switching the human's view.
- **Connect an MCP client.** [Configure stdio](../README.md#connect-over-mcp), then [send input and wait for a specific result](mcp.md#interact-with-a-session). Use [`wait_for_text`](mcp.md#wait-without-input) without input or [`get_logs`](mcp.md#read-retained-logs) for retained output.
- **Follow activity.** [Subscribe from the CLI](mcp.md#watch-session-activity), [read queued events through tools](mcp.md#mcp-tool-subscriptions), or [receive native MCP notifications](mcp.md#native-mcp-events). An event signals activity, not success.
- **Use named controls.** [Inspect the application snapshot](semantic-controls.md), [find a control](semantic-controls.md#role-and-accessible-name-selectors), then [check its state](semantic-controls.md#semantic-conditions). This requires an application provider.

## Reproduce a result

- [Run a tape](tape-scripting.md) to repeat a sequence of actions. Read the [picker tape](../examples/theme.tape) before running it. Tapes can execute local commands.
- [Save a frame](sessions.md#save-evidence) or [record and export a video](sessions.md#record-and-export-video). CLI `mark` and `markers` correspond to MCP [`mark_recording` and `list_markers`](mcp.md#recording-markers). For background exports, see [MCP Tasks](mcp.md#mcp-video-export-tasks).
- [Write TypeScript tests](typescript-client.md) with isolated sessions. Choose [what Vitest saves on failure](typescript-client.md#choose-semantic-failure-evidence) before testing with sensitive data.

## Build an integration

| Interface | Contract |
| --- | --- |
| Rust | [Embed sessions, read frames, and watch events](rust-library.md) |
| External test client | [JSON Lines over `terma driver`](driver-protocol.md) |
| Application provider | [OpenTUI adapter](../packages/opentui/README.md) and [semantic socket protocol](semantic-protocol.md) |
| Stored data | [Schemas for frames, recordings, and edit plans](../schemas) |

For contributors: [code map](../CONTRIBUTING.md#code-map) · [glossary](../CONTEXT.md#glossary) · [release preparation](releasing.md).
