# Changesets

`@reyamira/terma`, `@reyamira/terma-test`, `@reyamira/terma-opentui`, and the native binary packages form one fixed-version group.

For user-facing npm changes, create a changeset with `bun run changeset` and commit the generated
metadata. Release preparation must keep npm manifests, `Cargo.toml`, `Cargo.lock`, and `bun.lock` on
the same version. See [release preparation](../docs/releasing.md) for local validation and publication prerequisites.
