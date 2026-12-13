# Releasing Terma

This guide is for maintainers. To use Terma, see [installation and upgrades](install.md).

Prepare the CLI, Rust library, TypeScript client, OpenTUI adapter, and native packages together.
Keep the upstream MIT attribution in `LICENSE` and the dependency notices in `THIRD_PARTY_LICENSES.md`.

## Local Toolchain

Follow the [CLI installation](install.md#install-the-cli) and [JavaScript build](install.md#javascript-integrations) instructions at the revision you intend to release.
Run `terma --version` to check which binary is on `PATH`.

## Prepare The Version

Align the `reyamira-terma` Cargo package and all seven npm packages in the `@reyamira` Changesets fixed group.
Keep the Rust library target and executable named `terma`; the unrelated `terma` crate is not this project's package.
The npm names are `@reyamira/terma`, `@reyamira/terma-test`, `@reyamira/terma-opentui`, `@reyamira/terma-darwin-arm64`, `@reyamira/terma-darwin-x64`, `@reyamira/terma-linux-arm64-gnu`, and `@reyamira/terma-linux-x64-gnu`.

1. Record public-facing changes with Changesets before preparing a release.
2. Run `bun run version-packages` when preparing the aligned package group.
3. Set the same version in `Cargo.toml` and refresh the `reyamira-terma` entry in `Cargo.lock`.
4. Keep workspace versions and native optional dependencies aligned in `bun.lock`.
5. Confirm that generated changelogs describe Terma rather than an upstream release.

Native packaging compares `terma --version` with its npm manifest. Do not bypass package-set checks.
Keep the OpenTUI adapter and TypeScript client at the same release version.

## Validate Local Artifacts

Choose the relevant checks from `AGENTS.md`. Assemble packages without publishing:

```bash
bun run --cwd packages/opentui release:check
bun run build:npm
bun run validate:npm
cargo package --list -p reyamira-terma
cargo package -p reyamira-terma
```

Validate packed artifacts in clean Bun and Node/Vitest consumers before release.
Check the global CLI, MCP over npx, native binary selection on each supported platform, and the adapter against its supported OpenTUI versions.
Local source use must not depend on a renamed native package already existing in npm.

## Stage The Release

Select the exact release commit and manually dispatch `.github/workflows/npm-release.yml` with `publish=false` at that commit.
Do not use a moving branch as the artifact identity.

The workflow produces the `github-release` artifact with `SHA256SUMS` and these archives:

- `terma-v<version>-darwin-arm64.tar.gz`
- `terma-v<version>-darwin-x64.tar.gz`
- `terma-v<version>-linux-arm64-gnu.tar.gz`
- `terma-v<version>-linux-x64-gnu.tar.gz`

Check the workflow commit, archive contents, checksums, binary versions, and npm package checks before approving these staged artifacts.
Staging does not authorize a tag, a public GitHub release, or registry publication.
Obtain explicit permission for each action before proceeding.

## Publication Prerequisites

Publishing is an irreversible external action and requires explicit release authorization.
Before enabling publication, establish all of these conditions:

- Verify registry identity and owner access for `reyamira-terma` and every package in the `@reyamira` fixed group.
- Verify package names, versions, contents, native optional dependencies, licenses, and repository metadata in the packed artifacts.
- Confirm that package metadata and GitHub workflow settings identify `reyamira/terma`, not the upstream repository.
- Confirm that the release workflow built and validated the exact approved commit with `publish=false`.
- Confirm each npm package's trusted-publisher binding to `reyamira/terma` and `.github/workflows/npm-release.yml`.
- Confirm that Cargo credentials belong to an authorized owner of `reyamira-terma`. Never put registry tokens in this repository.

Do not reuse upstream publishing credentials or bindings.
The first npm publication requires separate authorization, including any bootstrap needed to configure trusted publishing.
Publish only already validated tarballs during that bootstrap.
Revoke temporary bootstrap credentials after configuring trusted publishing.

For subsequent releases, run the same workflow with `publish=true` on the approved release tag. Check the run's commit and npm provenance for all seven packages.
Use the publishing run's `github-release` archives and checksums for GitHub Releases so the binaries match the npm packages.

## Verify The Published Release

After authorized publication, install the published artifacts in clean consumers before announcing availability.
Verify `reyamira-terma` installation, `npm install -g @reyamira/terma`, `npx @reyamira/terma@<version> --version`, native npm selection, and the supported Bun and Node consumers.
Verify the [picker workflow](../README.md#try-a-task) and the [TypeScript test](../packages/test/README.md).
Only after these installation checks pass, align the source documentation and site with the verified installation commands.
Update the [README](../README.md#install) and [installation guide](install.md) together.
Keep source build instructions available for contributors and pinned revisions.
