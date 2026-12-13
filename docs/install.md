# Install Terma

The `terma` executable includes the CLI, the MCP server, and the test driver. You only need JavaScript tooling for the [TypeScript client](#typescript-and-vitest) or the [OpenTUI adapter](#opentui).

## Package preview

**Terma 0.7.0 is not published yet.** For now, [build the CLI from source](#install-the-cli) and use the [local JavaScript packages](#javascript-integrations).
After publication, choose the package for your task:

| Task | Planned command |
| --- | --- |
| Install the prebuilt CLI, MCP server, and test driver | `npm install -g @reyamira/terma` |
| Start the MCP server without a global install | `npx --yes @reyamira/terma@0.7.0 mcp` |
| Build the CLI from the Rust crate | `cargo install reyamira-terma --locked` |
| Test a terminal app with Vitest | `npm install -D @reyamira/terma-test vitest` |
| Expose semantic controls from an OpenTUI app | `npm install @reyamira/terma-opentui` |

The Cargo build requires Rust 1.93 or later and Zig 0.15.2.
The planned [GitHub release](https://github.com/reyamira/terma/releases) includes prebuilt binaries and `SHA256SUMS` for macOS and GNU/Linux on arm64 and x64.
Both `@reyamira/terma` and `@reyamira/terma-test` select the matching native package. Keep npm optional dependencies enabled.
The npm launcher requires Node.js 22.x from 22.15.0, or 23.11.0 or later. It does not require Rust or Zig.
Use only trusted MCP clients. They can run commands with your account permissions.

## Install the CLI

The Cargo package is `reyamira-terma`. Its executable and [Rust library](rust-library.md) are both named `terma`.
The `terma` package on crates.io belongs to a different project.

Use macOS or Linux with Git, Rust 1.93 or later, and **Zig 0.15.2**. The build downloads the pinned Ghostty terminal core.

```bash
git clone https://github.com/reyamira/terma.git
cd terma
cargo install --path . --locked
```

If you already have the source, run just the `cargo install` command from its root. For a specific release, use the source for that tag instead of the default branch.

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

## Upgrade

Check [GitHub Releases](https://github.com/reyamira/terma/releases) for tagged versions and release notes. The guides on `main` describe the source on that branch.

1. Select the source revision you want to use. For a tagged version, read the guides at that tag.
2. Run `cargo install --path . --locked` from its root. If you built a different revision with the same version, add `--force` to replace the installed binary.
3. Check `terma --version` and restart your MCP client so it launches the new server.

When upgrading to 0.7.0, remove `--allow-launch` from older MCP configurations.
Use `terma mcp` only with trusted clients: they can start and restart commands as your user.

Running sessions keep their original daemon. If a command reports a missing capability, save your work before restarting the affected session. Stop and recreate an affected workspace only after saving work in **all** its panes.

## JavaScript integrations

Use the same Terma source revision for the executable and the JavaScript packages. Build the packages once with Bun 1.4.5 and Node.js 26.4 or later with npm 11 or 12.

From the Terma source directory:

```bash
export TERMA_SOURCE="$PWD"
bun install --frozen-lockfile
bun run build:npm
```

In the same shell, change to your application directory. Choose the integration you need below. Keep the source directory available while your project depends on it.

### TypeScript and Vitest

```bash
bun add -d "$TERMA_SOURCE/packages/test" vitest
export TERMA_BINARY="$(command -v terma)"
"$TERMA_BINARY" --version
```

Set `TERMA_BINARY` in each environment that runs the tests. The client checks an explicit `binaryPath` first, then `TERMA_BINARY`, then the matching native package.

Run the [first Vitest test](../packages/test/README.md) or see [sessions, snapshots, and failure evidence](typescript-client.md).

### OpenTUI

In an existing OpenTUI application, add the provider:

```bash
bun add "$TERMA_SOURCE/packages/opentui"
```

Use `@opentui/core` 0.4.x from 0.4.1 or 0.9.x from 0.9.17. [Connect the provider to your renderer](../packages/opentui/README.md), then launch your app with `--host opentui`.

## Troubleshooting

- **Command not found:** Check `command -v terma`. Cargo normally installs into `$HOME/.cargo/bin`. If the MCP client uses a different `PATH`, set `command` to the absolute executable path.
- **Ghostty build fails:** Check `zig version`. Put Zig 0.15.2 first on `PATH`, even if a newer version is installed. For a keg-only Homebrew install, use `export PATH="$(brew --prefix zig@0.15)/bin:$PATH"`.
- **Bun warns about an optional `@reyamira` platform package:** If installation succeeds, use `TERMA_BINARY` to select your installed executable. Missing optional packages do not prevent this configuration from working.
- **MCP lists no sessions:** Run `terma list` as the same local user. Check that server and CLI use the same `TERMA_RUNTIME_DIR` if set. Use `list_sessions {"all":true}` to include exited/stale entries. Start with `terma start`, MCP `start_session`, or `terma run` for a workspace.
