# TypeScript Client

The local `@terma/test` package exposes `terma driver` as isolated typed test sessions.
The fork's package names do not imply npm publication.

Build this checkout with Rust 1.93 or newer, Zig 0.15.2, Bun 1.3.14, and Node 24/npm 11:

```bash
cargo install --path . --locked
bun install --frozen-lockfile
bun run build:npm
```

Add this checkout's `packages/test` directory as a local dependency in the consumer and install Vitest there.
Set `TERMA_BINARY` to the absolute path of the installed `terma` executable.
Native package manifests cover macOS and GNU/Linux on arm64 and x64; do not assume registry binaries are available.

## Launch And Interact

```ts
import { Terma } from "@terma/test"

await using terminal = await Terma.make({
  artifacts: {
    directory: ".terma-artifacts",
    onFailure: true,
    includeTranscript: false,
    includeRecording: true,
  },
})
await using session = await terminal.launch({
  command: ["/absolute/path/to/my-terminal-app"],
  viewport: { cols: 100, rows: 30 },
  inheritEnv: false,
  env: { TERM: "xterm-256color", HOME: "/tmp/test-home" },
  record: "on-failure",
})

await session.screen.waitForText(/Ready/)
await session.keyboard.type("help")
await session.keyboard.press("Enter")

const text = await session.screen.text()
const frame = await session.screen.frame()
const logs = await session.logs.text()
const transcript = await session.transcript.ansi()

expect(text).toMatchSnapshot()
expect(frame).toMatchSnapshot()

const exit = await session.waitForExit({ timeoutMs: 5_000 })
expect(exit).toMatchObject({ reason: "exited", exit: { code: 0 } })
```

When using `cargo build --release` from this checkout, pass `binaryPath: "./target/release/terma"` or set `TERMA_BINARY`.
Resolve this path from the consumer's working directory.

## Stable Snapshots By Default

`session.screen.text()` and `session.screen.frame()` wait for a settled capture and reject deadline or output-closed fallback by default. A test that intentionally needs an intermediate frame can request it explicitly:

```ts
const capture = await session.screen.capture({ allowIncomplete: true })
console.log(capture.reason, capture.text, capture.frame)
```

## Keyboard Input

Keyboard presses are typed as the sequences Terma encodes exactly, such as `"Enter"`, `"ArrowDown"`, or `"Control+C"`. Use `session.keyboard.write(bytes)` when a test deliberately needs exact terminal bytes outside that supported key set.

## Vitest Matchers And Failure Evidence

Standard `toMatchSnapshot()` and `toMatchInlineSnapshot()` remain the simplest snapshot format because visible text is reviewable in source control. A screen-aware assertion writes configured artifacts on failure:

```ts
import { expect } from "vitest"
import { extendTermaMatchers } from "@terma/test/vitest"

extendTermaMatchers(expect)

await expect(session).toHaveScreenText("Ready\n\nChoose an option")
await expect(session.screen.text()).resolves.toMatchInlineSnapshot()
```

`session.writeArtifacts(name)` and failing `toHaveScreenText(...)` assertions can write `screen.txt`, `screen.json`, `screen.svg`, `logs.txt`, and `metadata.json`. Environment variable values are redacted in metadata. `transcript.ansi` and `recording.terma` are opt-in because terminal streams and typed input may contain secrets.

Wrap ordinary snapshot assertions when evidence should be saved on any thrown assertion:

```ts
await session.withArtifactsOnFailure("settings-snapshot", async () => {
  await expect(session.screen.text()).resolves.toMatchSnapshot()
})
```

## Recordings And Resize

Enable a recording with `record: true` or `record: "on-failure"`; a test may explicitly save it before disposing the session:

```ts
await session.resize({ cols: 120, rows: 40 })
await session.saveRecording("artifacts/navigation.terma")
```
