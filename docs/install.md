# Install Terma

One `terma` executable includes the CLI, MCP server, and test driver. Choose one installation method for your machine.

## Install the CLI

For macOS or GNU/Linux (glibc) on arm64 or x64, npm installs the matching native executable. Keep optional dependencies enabled.
The npm launcher requires Node.js 22.x from 22.15.0, or 23.11.0 or later. It does not require Rust or Zig.

| Task | Command |
| --- | --- |
| Install the prebuilt CLI, MCP server, and test driver | `npm install -g @reyamira/terma` |
| Start the MCP server without a global install | `npx --yes @reyamira/terma@0.7.0 mcp` |
| Build the CLI from the Rust crate | `cargo install reyamira-terma --locked` |

For a standalone binary without Node.js, download the archive for your platform and `SHA256SUMS` from [GitHub Releases](https://github.com/reyamira/terma/releases/latest).
Compare the archive's SHA-256 digest with the matching line before extracting it. Put the extracted `terma` executable on your `PATH`.

Use only trusted MCP clients. They can run commands with your account permissions.

### Check your installation

Check the binary and run a command in a disposable terminal:

```bash
terma --version
terma show -- printf 'Terma is ready\n'
```

The second command should print `Terma is ready`. It does not leave a session running. Next, [connect an agent](../README.md#set-up-your-agent) or [try the theme picker](../README.md#try-a-task).

| For this task | You also need |
| --- | --- |
| Use [MCP](mcp.md) | A trusted client that can launch a local stdio server under your account; `terma mcp` includes app launch and restart tools |
| Use the [agent skill](../skills/terma/SKILL.md) | A skill loader and shell access to `terma` |
| Run the [picker](../site/theme.py) | Python 3, with no additional packages |
| [Export an MP4](sessions.md#record-and-export-video) | `ffmpeg` on `PATH` |

## Build from source

The Cargo package is `reyamira-terma`. Its executable and [Rust library](rust-library.md) are both named `terma`.
The `terma` package on crates.io belongs to a different project.

Use macOS or Linux with Git, Rust 1.93 or later, and **Zig 0.15.2**. The build downloads the pinned Ghostty terminal core.

```bash
git clone https://github.com/reyamira/terma.git
cd terma
cargo install --path . --locked
```

If you already have the source, run just the `cargo install` command from its root. For a specific release, use the source for that tag instead of the default branch.

## Upgrade

Check [GitHub Releases](https://github.com/reyamira/terma/releases) for tagged versions and release notes. The guides on `main` describe the source on that branch.

1. For npm, run `npm install -g @reyamira/terma@latest`. For Cargo, run `cargo install reyamira-terma --locked`.
2. For a standalone install, replace the executable with the verified binary from the new release. For a checkout, rebuild from the selected revision.
3. Check `terma --version` and restart your MCP client so it launches the new server.

When upgrading to 0.7.0, remove `--allow-launch` from older MCP configurations.
Use `terma mcp` only with trusted clients: they can start and restart commands as your user.

Running sessions keep their original daemon. If a command reports a missing capability, save your work before restarting the affected session. Stop and recreate an affected workspace only after saving work in **all** its panes.

## JavaScript integrations

Run these commands in your application directory. You do not need a Terma checkout.

### TypeScript and Vitest

```bash
npm install -D @reyamira/terma-test vitest
```

The client selects the native executable automatically. To override it, pass `binaryPath` to `Terma.make()` or set `TERMA_BINARY`. An explicit path takes precedence.

Run the [first Vitest test](../packages/test/README.md) or see [sessions, snapshots, and failure evidence](typescript-client.md).

### OpenTUI

In an existing OpenTUI application, add the provider:

```bash
npm install @reyamira/terma-opentui
```

Use `@opentui/core` 0.4.x from 0.4.1 or 0.9.x from 0.9.17. [Connect the provider to your renderer](../packages/opentui/README.md), then launch your app with `--host opentui`.

## Troubleshooting

- **Command not found:** Check `command -v terma`. Cargo normally installs into `$HOME/.cargo/bin`. If the MCP client uses a different `PATH`, set `command` to the absolute executable path.
- **Ghostty build fails:** Check `zig version`. Put Zig 0.15.2 first on `PATH`, even if a newer version is installed. For a keg-only Homebrew install, use `export PATH="$(brew --prefix zig@0.15)/bin:$PATH"`.
- **Missing native package:** Reinstall the CLI with `npm install -g --include=optional @reyamira/terma`. For TypeScript tests, you can also point `TERMA_BINARY` at an installed executable.
- **MCP lists no sessions:** Run `terma list` as the same local user. Check that server and CLI use the same `TERMA_RUNTIME_DIR` if set. Use `list_sessions {"all":true}` to include exited/stale entries. Start with `terma start`, MCP `start_session`, or `terma run` for a workspace.
