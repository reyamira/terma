# Releasing Terma

This guide is for maintainers. To use Terma, see [installation and upgrades](install.md).

Prepare the CLI, Rust library, TypeScript client, OpenTUI adapter, and native packages together.
Keep the upstream MIT attribution in `LICENSE` and the dependency notices in `THIRD_PARTY_LICENSES.md`.

## Local Toolchain

Follow the [CLI installation](install.md#install-the-cli) and [JavaScript build](install.md#javascript-integrations) instructions at the revision you intend to release.
Run `terma --version` to check which binary is on `PATH`.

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

- Reyamira controls the intended crate name and npm scope, with access to every package in the aligned set.
- Package repository metadata and GitHub workflow settings identify `reyamira/terma`, not the upstream repository.
- The release workflow builds and validates the intended commit without publishing first.
- Each npm package has a trusted-publisher binding to `reyamira/terma` and its release workflow.
- Cargo credentials belong to an authorized owner of the crate. No registry tokens enter this repository.

Do not reuse upstream publishing credentials or bindings.
If npm requires a first-publication bootstrap, authorize it separately and publish only an already validated tarball.
Revoke temporary bootstrap credentials after trusted publishing is configured.

## Verify the release

Check the published artifacts and install them in clean consumers before announcing availability.
Verify the CLI version, the [picker workflow](../README.md#try-a-task), and the [TypeScript test](../packages/test/README.md).
Only then add the verified distribution commands to the [README](../README.md#install) and [installation guide](install.md).
Keep the source build instructions available for contributors and pinned revisions.
