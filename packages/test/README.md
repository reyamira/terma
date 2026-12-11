# @terma/test

Typed terminal application control and testing client for `terma driver`, with stable screen snapshots, keyboard interaction, readable logs, recordings, and opt-in failure evidence.

Install the package alongside Vitest:

```bash
bun add -d @terma/test vitest
```

The matching native `terma` binary is installed automatically on macOS or GNU/Linux on arm64 or x64:

```ts
import { Terma } from "@terma/test"

await using terminal = await Terma.make()
```

For custom builds, the runtime resolves `binaryPath` first, then `TERMA_BINARY`, then the installed native package.

Visible screen text and frames are stable snapshot surfaces:

```ts
await using session = await terminal.launch({ command: ["my-tui"] })
await session.screen.waitForText("Ready")
expect(await session.screen.text()).toMatchSnapshot()
```

For line-oriented output, use `session.logs.text()`; for exact ANSI/VT bytes, use `session.transcript.ansi()`.
Artifact and recording configuration is opt-in because terminal output and input may contain secrets.
See `docs/typescript-client.md` in the source checkout for the complete workflow.
