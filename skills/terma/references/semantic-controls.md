# Semantic controls

Use semantic controls when the application supplies them. Ordinary screen and keyboard control remains the fallback.

## Discover before acting

1. Launch an OpenTUI app with `--host opentui`.
2. Wait for a visible readiness cue and inspect the screen.
3. Read `terma show app --format semantic` or MCP `get_semantic_snapshot {"name":"app"}`.
4. Inspect the control's ID, role, accessible name, state, element identity, and advertised actions.

The host answers terminal probes; it does not add a semantic provider to an app.
An empty fallback snapshot can mean no provider. It does not prove that a control is absent.
If the app is still starting, wait for visible readiness before another read.
If no provider is available after readiness, use the visible screen and keys. Do not keep retrying semantic reads.
Provider and protocol errors need investigation, not a claim of zero controls.

## Select, act, and verify

Use exact IDs or exact role and accessible name. Narrow ambiguous matches by ancestor or descendant before choosing a position.
Keep the same pane for discovery, conditions, and actions.
Check authorization and the node's advertised actions before activation.

For a discovered button named `Save Changes` inside control `profile`:

```bash
terma wait-semantic app enabled --role button --label 'Save Changes' --within profile
terma act app activate --role button --label 'Save Changes' --within profile
```

Verify the resulting state or screen. An action receipt confirms dispatch, not completion of the user's goal.
A receipt's `element` identifies that particular node. Pass it as `--element N` to reject a replacement with the same ID.
Never automatically repeat an action after a deadline or connection loss. The app's handler might already have run.

## Conditions and counts

Assertions read once. Waits first check state; waiting for later changes requires a provider with `semantic.events`.
Use `wait-semantic` for a state transition and `wait-count` for an exact collection count, rather than snapshot polling.
A missing or disconnected provider cannot prove absence or zero.
State and count waits default to 5000 milliseconds. Assertion and action deadlines default to 1000 milliseconds.
Semantic limits accept 1–30000 milliseconds. CLI waits use `--timeout`; assertions and actions use `--deadline-ms`.

See [selectors and MCP equivalents](https://github.com/reyamira/terma/blob/main/docs/semantic-controls.md) for full arguments.
See [isolated testing](testing.md) for locators without a named session.
