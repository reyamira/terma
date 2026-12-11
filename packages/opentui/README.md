# @terma/opentui

Expose a consistent semantic snapshot from any OpenTUI application controlled by Terma.

```bash
bun add @terma/opentui @opentui/core
```

Pass the application's live `CliRenderer` during startup:

```ts
import { provideTerma } from "@terma/opentui"

const terma = provideTerma(renderer, {
  application: { name: "my-tui", version: "1.0.0" },
})

renderer.once("destroy", () => terma.close())
```

Outside Terma the integration is a no-op.
Launch the application with Terma's OpenTUI host profile, then inspect the semantic tree:

```bash
terma start app --host opentui -- my-tui
terma show app --format semantic
```

The package walks the live OpenTUI render tree and consistently discovers visible focused editors,
focusable controls, and reachable mouse targets. It derives roles, labels, focus state, and live
numeric element handles without requiring every application to maintain its own walker.

`elements(renderer)` and `semanticSnapshot(renderer)` are also exported for tests and custom
integrations.

This package is released with Terma's fixed-version package group. See the repository's
`docs/releasing.md` process rather than publishing this directory directly.
