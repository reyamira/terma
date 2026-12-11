# TypeScript Client

The local `@terma/test` package exposes `terma driver` as isolated typed test sessions.
The fork's package names do not imply npm publication.

Build this checkout with Rust 1.93 or newer, Zig 0.15.2, Bun 1.4.5, and Node 26.4 or newer with npm 11:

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

## Mouse Input

Use zero-based cell coordinates within the session viewport:

```ts
await session.mouse.click(2, 3)
await session.mouse.click(4, 1, { button: "secondary" })
await session.mouse.move(5, 2)
await session.mouse.drag(0, 0, 4, 2, { steps: 2, paceMs: 0 })
```

Each method returns `Promise<void>` and sends one complete gesture.
Clicks use the primary button by default.
Moves send one motion event without a pressed button.
Drags use the primary button, with 10 steps and 8 milliseconds between events by default.
`steps` accepts integers from 1 through 1000.
`paceMs` accepts non-negative integer milliseconds.
The driver rejects drags when `(steps + 1) * paceMs` exceeds 30,000 milliseconds.
Coordinates and numeric options must be safe integers.
The client rejects values that JSON cannot preserve; Rust validates gesture ranges and viewport bounds.

The application must enable mouse reporting.
Moves require any-event tracking (DECSET 1003).
Drags require button-event tracking (DECSET 1002) or any-event tracking.
Unsupported gestures reject without sending a partial press.
A rejected gesture does not close the session.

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

For structured pointer capture, launch with both `record` and `recordPointer: true`:

```ts
await using session = await terminal.launch({
  command: ["/absolute/path/to/my-terminal-app"],
  record: true,
  recordPointer: true,
})
await session.mouse.click(2, 3)
await session.saveRecording("artifacts/pointer.terma")
```

`recordPointer: true` selects recording format v2 and requires a recording path or temporary recording.
Without this option, recordings keep format v1.
