# Contributing

Use this guide to find the code for a change. [AGENTS.md](AGENTS.md) contains repository rules, toolchain versions, and full checks.

## Code map

An agent request enters through MCP, the CLI, or the TypeScript client.
CLI commands and MCP tools share named-session operations; the TypeScript driver uses isolated embedded sessions.
Connection handles, stream delivery, cancellation, and background task management remain transport-specific.

| Area | Source and tests |
| --- | --- |
| CLI commands and help | [src/main.rs](src/main.rs); process-level coverage in [tests/cli.rs](tests/cli.rs). |
| Shared named-session operations | Declare the name, request, successful result, read-only policy, and optional CLI name in [src/operations.rs](src/operations.rs). [Lifecycle](src/lifecycle.rs), [terminal](src/operations/terminal.rs), [workspace](src/operations/workspace.rs), [semantic](src/operations/semantic.rs), [events](src/operations/events.rs), and [recording](src/operations/recording.rs) own the types and behavior. |
| MCP for named sessions and workspaces | [src/mcp.rs](src/mcp.rs) builds discovery and validates calls from that contract. [Dispatch](src/mcp/dispatch.rs) matches the generated requests. [Events](src/mcp/events.rs) and [tasks](src/mcp/tasks.rs) retain connection state. See [tests/cli.rs](tests/cli.rs) for process tests. |
| TypeScript bindings | Run `cargo run --example operation_bindings` after contract changes. Commit the generated [named-session](packages/test/src/operations.generated.ts) and [driver](packages/test/src/driver.generated.ts) types. CI checks both with `--check`. |
| TypeScript requests for isolated sessions | [packages/test/src/index.ts](packages/test/src/index.ts) starts `terma driver`; [src/driver.rs](src/driver.rs) dispatches JSON Lines requests to embedded sessions. Tests live [beside the client](packages/test/src/index.test.ts) and inside the driver. [vitest.ts](packages/test/src/vitest.ts) adds the Vitest adapter. |
| PTY lifecycle and named-session control | [src/session.rs](src/session.rs) owns embedded sessions and the named-session socket protocol; [src/workspace.rs](src/workspace.rs) owns windows, panes, layout, attachment, and composed recording. Both contain tests. |
| Waiting, assertions, and events | [src/session/conditions.rs](src/session/conditions.rs), its [helpers](src/session/conditions), and [src/session/events.rs](src/session/events.rs); inline tests cover these contracts. |
| Application-provided semantics | [src/semantic.rs](src/semantic.rs) handles the application socket. [OpenTUI index.ts](packages/opentui/src/index.ts) maps controls, and [provider.ts](packages/opentui/src/provider.ts) handles the provider connection. See inline Rust tests and [OpenTUI tests](packages/opentui/src/index.test.ts). |
| Terminal output and artifacts | [src/terminal_core.rs](src/terminal_core.rs) wraps Ghostty; [src/frame.rs](src/frame.rs) defines structured screens. [shot.rs](src/shot.rs), [render.rs](src/render.rs), and [recording.rs](src/recording.rs) capture, render, and replay them. Tests are inline; wire formats live in [schemas](schemas). |
| Tape scripts | [src/tape.rs](src/tape.rs), called by the CLI; inline tests and [tests/cli.rs](tests/cli.rs). |
| Website | [SolidBase routes](site/src/routes), [theme](site/src/theme), [replay player](site/src/player), and [public assets](site/public/assets). |

## Boundaries to preserve

- Keep Ghostty terminal ownership on one thread. Its terminal objects are not `Send` or `Sync`.
- Keep MCP and driver adapters separate: MCP controls named sessions; the driver manages isolated embedded sessions.
- Reuse operation parameters and results in the [driver contract](src/driver/contract.rs). Declare driver-specific receipts where protocol v1 differs. Keep cancellation, streaming, and task state in the adapters.
- Keep named-session protocol changes additive. Follow the compatibility and capability rules in [AGENTS.md](AGENTS.md).
- Treat application semantics as optional provider data, not inferred screen text. See the [semantic protocol](docs/semantic-protocol.md).
- Keep public commands, client types, protocol docs, and agent guidance aligned. Use [AGENTS.md](AGENTS.md) for the affected documentation list.

## Focused checks

Run `zig version` before the first Rust build. The pinned Ghostty core requires **0.15.2**, not the latest Zig release.
If another version appears, put the directory containing Zig 0.15.2 first on `PATH` in your build shell.
The CLI integration tests use `python3` to start a detached process on Linux and macOS.

Run commands from the repository root. Select the affected module or test while working:

```bash
cargo test --lib driver::tests::
cargo test --lib session::conditions::
cargo test --lib semantic::
cargo test --test cli mcp_
bun run --cwd packages/test test
bun run --cwd packages/opentui test
```

The TypeScript client test command builds the local Rust binary first. Both TypeScript packages also provide a `typecheck` script.
Use the full checks in [AGENTS.md](AGENTS.md) before finishing code changes; this list does not replace them.

Pull requests and branch pushes run Rust and TypeScript tests and install packed consumers with npm 11 and 12.
Pull requests and non-default branches use the debug binary.
Default-branch pushes, tags, and manual CI runs use a release build. They also check Cargo packaging and test the packed OpenTUI adapter in clean consumer projects.

## Issues and pull requests

For bugs, include the version or commit, installation method, OS, target application, exact reproduction steps, and expected and actual results.
Use a small example with synthetic terminal data where possible. The [bug report form](.github/ISSUE_TEMPLATE/bug_report.yml) prompts for these details.

Keep pull requests focused. Explain the behavior change and list checks actually run, their results, and any limits.
The [PR template](.github/pull_request_template.md) provides a short outline.
Follow [docs/releasing.md](docs/releasing.md) for Changesets, package preparation, and publication; a contribution does not authorize publication.

## Terminal data and privacy

Treat reports and attachments as public. Terminal data can contain commands, typed input, tokens, private paths, hostnames, and application content.
Recordings (`.terma` and older `.termctrl` files) can retain both input and output, including content absent from the final screen.
Review screenshots, logs, ANSI dumps, JSON frames, recordings, and video before sharing. Prefer a clean synthetic reproduction over editing a sensitive recording.
Do not post credentials or private runtime files. For sensitive security details, ask for a secure reporting route without disclosing those details publicly.

## Website preview

Use Bun and Node.js as listed above. From the repository root:

```bash
bun install --frozen-lockfile
bun run site:build
bun run site:preview --host 127.0.0.1 --port 8080
```

Open <http://127.0.0.1:8080>. Check search, demo controls, copy buttons, links, and narrow screens. Only `site/dist/client/` contains the static site.

To check Cloudflare Pages locally, run `wrangler pages dev dist/client --ip 127.0.0.1` from `site/` after the build.
Use `site/` as the Pages project directory so Wrangler includes `functions/` alongside the static output.
Start the film and skip ahead before it finishes loading. A byte-range request to `/replays/orbit.mp4` should return `206 Partial Content`.

For live edits, use `bun run site:dev`. Edit the original files in `docs/` and `skills/terma/`, not the generated Markdown copies.
Restart the dev server after changing a guide. The agent page and `llms.txt` share the skill's CLI and MCP examples.
The production build adds the Markdown guide index and Pagefind search. Check the skill archive at `/skills/terma.tar.gz` before distributing it.

Run `bun site/orbit/orbit.ts` to try the Orbit task board. To refresh the replay, install Vim, Bash, and `sed`. Run `bun site/scripts/capture-orbit.ts target/release/terma` from the repository root.

The script opens a private workspace, creates a broken theme map, and fixes it through the app's pane. It checks the unsaved editor buffer and focus before cleanup. Review the frames, control labels, commands, and equivalent MCP calls in `site/public/replays/orbit.json` before sharing. Never add a raw recording to the public directory.

The homepage film uses a separate capture. `site/film/footage/desktop.mp4` contains the reviewed desktop footage, including keyboard and click effects from the bundled HyperFrames library. It shows two real Terma sessions replayed side by side with extra reading time. Rendering does not require a Claude account or access to raw terminal data. To render with Chrome and FFmpeg from the repository root:

```bash
mkdir -p site/film/assets site/film/renders
cp site/public/assets/{mark.svg,inter-tight.woff2} site/film/assets/
npx hyperframes@0.10.40 check site/film
npx hyperframes@0.10.40 render site/film --quality delivery --video-frame-format png --crf 18 -o site/film/renders/orbit.mp4
ffmpeg -i site/film/renders/orbit.mp4 -c copy -movflags +faststart site/film/renders/web.mp4
ffmpeg -ss 17 -i site/film/renders/web.mp4 -frames:v 1 -quality 90 site/film/renders/orbit.webp
```

Edit the camera moves and closing title in `site/film/index.html`. Review the render before copying `web.mp4` and `orbit.webp` to `site/public/replays/` as `orbit.mp4` and `orbit.webp`. If you replace the footage, use a private display and disposable project. Check every visible path, command, and response before sharing.

Stop the server when finished. A local preview does not deploy the site.
