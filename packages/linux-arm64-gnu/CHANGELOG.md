# @reyamira/terma-linux-arm64-gnu

History through 0.6.0 comes from `@kitlangton/terminal-control-linux-arm64-gnu`.

## 0.7.1

### Patch Changes

- Install the CLI, TypeScript client, and OpenTUI adapter from npm using the updated package guides. This patch adds GitHub Actions provenance to the npm packages and does not change the terminal API.

## 0.7.0

### Minor Changes

- 75bf2cf: `terma mcp` now includes `start_session` and `restart_session` by default. Remove `--allow-launch` from existing client configurations. Connect only trusted clients: they can run commands as the server user.
  
  Use `mark_recording` to add a named marker to a live recording. Use `list_markers` to read marker names and timestamps from a local recording.

## 0.6.0

## 0.5.0

## 0.4.1

## 0.4.0

### Minor Changes

- 797b975: Add `termctrl run` for visible foreground sessions, including optional names inferred from the executable basename, and add `termctrl mcp` for structured agent control through the official Rust MCP SDK.

## 0.3.1

## 0.3.0

## 0.2.0

### Minor Changes

- Add marker-based recording inspection and video edit plans for polished terminal demos.
