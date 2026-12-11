# Preparing Terma Packages

Terma is an independent local fork. Its crate and npm names do not imply registry publication or namespace ownership.
Use local builds until the fork has an authorized public release destination.
Keep the upstream MIT attribution in `LICENSE` and the dependency notices in `THIRD_PARTY_LICENSES.md`.

## Local Toolchain

Use Rust 1.93 or newer, Zig 0.15.2, Bun 1.4.5, and Node 26.4 or newer with npm 11.
From this checkout:

```bash
cargo install --path . --locked
bun install --frozen-lockfile
bun run build:npm
```

Git and network access are required to build the pinned Ghostty core. Video export also needs `ffmpeg`.
On keg-only Homebrew installations, prepend `/opt/homebrew/opt/zig@0.15/bin` to `PATH`.
For a local JavaScript consumer, use the package directories as local dependencies and select the built binary with `TERMA_BINARY`.

## Prepare The Version

Keep one aligned version across the `terma` crate, `@terma/test`, `@terma/opentui`, and native package manifests.
The native names are `@terma/darwin-arm64`, `@terma/darwin-x64`, `@terma/linux-arm64-gnu`, and `@terma/linux-x64-gnu`.

1. Record public-facing changes with Changesets before preparing a release.
2. Run `bun run version-packages` when preparing the aligned package group.
3. Set the same version in `Cargo.toml` and refresh the `terma` entry in `Cargo.lock`.
4. Keep workspace versions and native optional dependencies aligned in `bun.lock`.
5. Confirm that generated changelogs describe Terma rather than an upstream release.

Native packaging compares `terma --version` with its npm manifest. Do not bypass package-set checks.
Keep the OpenTUI adapter and TypeScript client at the same release version.

## Validate Local Artifacts

Choose the relevant checks from `AGENTS.md`. Assemble packages without publishing:

```bash
bun run build:npm
bun run validate:npm
cargo package --list
cargo package
```

Validate packed artifacts in clean Bun and Node/Vitest consumers before release.
Check native binary selection for each supported platform and the adapter against its supported OpenTUI versions.
Local source use must not depend on a renamed native package already existing in npm.

## Publication Prerequisites

Publishing is an irreversible external action and requires explicit release authorization.
Before enabling publication, establish all of these conditions:

- The fork owns the intended crate name and npm scope, with access to every package in the aligned set.
- Package repository metadata and GitHub workflow settings identify the actual fork, not the upstream repository.
- The release workflow builds and validates the intended commit without publishing first.
- Each npm package has a trusted-publisher binding to the actual fork and its release workflow.
- Cargo credentials belong to an authorized owner of the fork's crate. No registry tokens enter this repository.

Do not reuse upstream publishing credentials or bindings. Do not invent a repository URL for this local fork.
If npm requires a first-publication bootstrap, authorize it separately and publish only an already validated tarball.
Revoke temporary bootstrap credentials after trusted publishing is configured.

The release scripts and workflows do not establish ownership or prove that any Terma package is published.
After an authorized release, verify the registry artifacts and install them in clean consumers before announcing availability.
