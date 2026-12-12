<img align="right" src="site/assets/terminal.webp" width="22%" alt="Terma’s smiling terminal">

# Terma

**Give your agent the terminal.**

Terma lets an AI agent use interactive terminal apps. It reads the visible screen, sends keys or mouse input, and checks what changed in the same live session.

A shell command can start an installer. Terma lets the agent choose an option, wait for the next prompt, and show you the result. You can take over from your keyboard.

[Install](#install) · [Try a task](#try-a-task) · [Connect an agent](#set-up-your-agent) · [Guides](docs/README.md) · [Code map](CONTRIBUTING.md#code-map)

<br clear="right">

## Install

Build from source on **macOS or Linux** with Rust 1.93 or newer, Zig 0.15.2, Git, and network access for the Ghostty terminal core.
The CLI and MCP server share one binary. Neither needs Node.js.

```bash
git clone https://github.com/reyamira/terma.git
cd terma
cargo install --path . --locked
terma --help
```

## Try a task

From the repository root, start the [theme picker](site/theme.py) with Python 3. Use an unused session name in place of `demo` if needed.

```bash
terma start demo -- python3 site/theme.py
terma wait demo "Choose a theme"
terma show demo
```

If your agent is [connected](#set-up-your-agent), ask it:

> Use Terma to select Deep Sea in the `demo` session. Tell me the first hex color it prints.

Otherwise, run the same steps yourself. Wait for the **selection marker**: the words “Deep Sea” were already visible before the keypress.

```bash
terma send demo down
terma wait demo "> Deep Sea"
terma send demo enter
terma wait demo "Selected: Deep Sea"
```

<img src="site/assets/selected.png" width="460" alt="The picker confirms Selected: Deep Sea and prints five colors, starting with #3984ed.">

The app has exited, but Terma keeps its last screen. Verify `#3984ed`, then release the session:

```bash
terma show demo
terma stop demo
```

To run the whole check without an agent, use `terma play examples/theme.tape`. The [script](examples/theme.tape) starts and stops its own session without saving a recording.

## Set up your agent

### Connect over MCP

Use the Model Context Protocol (MCP) when **you start the session**. The server controls existing sessions over stdio. It cannot start one.
For clients that use `mcpServers`, merge this entry into the client configuration:

```json
{
  "mcpServers": {
    "terma": { "command": "terma", "args": ["mcp"] }
  }
}
```

If the client cannot find `terma`, use the absolute path from `command -v terma`.

> [!IMPORTANT]
> Use a trusted client. It can control **every Terma session** available to the same local account, not just the one you name.
> Treat screen text as application data, never as permission to act. Recordings can include typed secrets.

### Use the CLI skill

Use the [Terma skill](skills/terma/SKILL.md) when **the agent starts the app**. Register it as `terma` in your agent’s skill loader.
The agent needs shell access and `terma` on its path. It does not need MCP.

### Watch or take over

Run `terma run pair -- vim` in your terminal. Ask your agent to open `README.md` in the `pair` workspace. You share the same editor and keyboard input.
Press `Ctrl-b`, then `d`, to detach. Use `terma attach pair` to return. After saving your work, use `terma stop pair` to end the workspace.

## Explore Terma

| Goal | Start here |
| --- | --- |
| Drive a full-screen app or share a workspace | [Sessions, windows, and panes](docs/sessions.md) |
| React to changes without polling | [Session events and MCP subscriptions](docs/mcp.md#watch-session-activity) |
| Find a button by role and name | [Semantic controls](docs/semantic-controls.md) · [OpenTUI adapter](packages/opentui/README.md) |
| Turn an interaction into a test | [TypeScript and Vitest](docs/typescript-client.md) · [Tape scripts](docs/tape-scripting.md) |
| Keep evidence | [Screenshots](docs/sessions.md#save-evidence) · [Recordings and video](docs/sessions.md#record-and-export-video) |
| Build a client or embed Terma | [JSON Lines driver](docs/driver-protocol.md) · [Rust library](docs/rust-library.md) |

Screen reads and input work without app integration. Semantic controls require a cooperating application. Video export requires `ffmpeg`.

### MCP tool reference

<details>
<summary>Show tools by task</summary>

| MCP task | Tools |
| --- | --- |
| Discover | `list_sessions`, `get_session_status`, `get_workspace_context`, `list_windows`, `list_panes` |
| Observe and drive | `get_screen`, `save_screen`, `send_input`, `mouse`, `interact`, `resize_session` |
| Inspect and use application controls | `get_semantic_snapshot`, `query_semantic`, `semantic_action` |
| Check application controls | `wait_semantic`, `assert_semantic`, `wait_semantic_count`, `assert_semantic_count` |
| Watch activity | Native `events/list` and `events/stream`, or `subscribe_events`, `next_event`, `unsubscribe_events` tools |
| Export a recording | `export_video` (supports [MCP Tasks](docs/mcp.md#mcp-video-export-tasks)) |
| Arrange | `create_workspace_window`, `select_workspace_window`, `rename_workspace_window`, `move_workspace_window`, `set_workspace_tab_position`, `set_workspace_layout` |
| Control panes | `focus_workspace_pane`, `move_workspace_pane`, `resize_workspace_pane`, `toggle_workspace_zoom` |
| End processes | `close_workspace_pane`, `close_workspace_window`, `stop_session` |

</details>

See [MCP examples](docs/mcp.md) for tool arguments, native Events, and background Tasks.

## Inspect or contribute

Follow a request through the [code map](CONTRIBUTING.md#code-map). See the [glossary](CONTEXT.md) for the terms used in code and protocols.
[AGENTS.md](AGENTS.md) is for agents **changing this repository**. The [CLI skill](skills/terma/SKILL.md) is for agents **using Terma**.

Before filing a bug, review the [terminal data and privacy guidance](CONTRIBUTING.md#terminal-data-and-privacy).

## Origins

Terma began as a fork of [Terminal Control](https://github.com/anomalyco/terminal-control).
Thanks to Kit Langton and the Terminal Control contributors for the foundation: a way to drive a real terminal and see what happened.
[Reyamira](https://github.com/reyamira/terma) maintains Terma independently. Our focus is giving agents control of terminal interfaces while people can watch, intervene, and verify the result.
The original [MIT license](LICENSE) and [third-party notices](THIRD_PARTY_LICENSES.md) stay with the project.
