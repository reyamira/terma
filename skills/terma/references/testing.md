# Isolated tests

Use `@reyamira/terma-test` when testing an app, not when operating a user's existing session.
`Terma.make()` starts a private driver and owns isolated sessions. It does not connect to MCP or control named sessions.

Use the same Terma revision for the client and executable.
The packages are unpublished for 0.7.0; follow the [local package setup](https://github.com/reyamira/terma/blob/main/docs/install.md#typescript-and-vitest).
Set `TERMA_BINARY` to the installed executable when using local packages, or pass an absolute `binaryPath` to `Terma.make()`.

## Small consumer-visible test

After client setup, this Vitest example needs POSIX `sh`, not a Terma source checkout:

```ts
import { Terma } from '@reyamira/terma-test'
import { expect, test } from 'vitest'

test('updates the entered value', async () => {
  await using terminal = await Terma.make()
  await using session = await terminal.launch({
    command: [
      'sh', '-c',
      'printf "Value: "; read -r n; echo "Updated value: $((n + 1))"',
    ],
  })

  await session.screen.waitForText('Value:')
  await session.keyboard.type('41')
  await session.keyboard.press('Enter')
  await session.screen.waitForText('Updated value: 42')
  expect(await session.screen.text()).toContain('Updated value: 42')
})
```

`await using` closes each owned session and driver when its scope ends, including assertion failures.
Use isolated temporary homes and fixture directories when the app writes files. Set environment inheritance deliberately.
Wait for state changes; do not replace waits with sleeps, polling, or automatic input retries.

## Existing connections and evidence

For an existing MCP connection, `namedSessionRequest` builds typed `tools/call` parameters; the caller sends them.
It does not create a connection or driver. Check tool errors before reading the payload.
See [named-session calls](https://github.com/reyamira/terma/blob/main/docs/typescript-client.md#named-session-tools).

Enable only the failure artifacts the task needs. Screen and log artifacts remain sensitive even with redacted metadata.
For semantic failures, `artifacts.semantic: "redacted"` avoids terminal content; `"off"` disables automatic semantic evidence.
Recordings and transcripts are separate opt-ins. Redaction does not remove files from earlier runs.
See [matchers and evidence](https://github.com/reyamira/terma/blob/main/docs/typescript-client.md#vitest-matchers-and-failure-evidence) for configuration.
See [semantic testing APIs](https://github.com/reyamira/terma/blob/main/docs/typescript-client.md#semantic-actions-and-conditions) for locators and state checks.
