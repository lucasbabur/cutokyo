# Vendored dependencies

`keyhog` and its `vyre` dependency were pinned as git dependencies on
`github.com/santhreal/keyhog` and `github.com/santhreal/vyre`. Both repositories
were removed in November 2026, so a fresh checkout could not resolve them. The
crates.io releases are not substitutes: `keyhog-scanner` 0.5.86's build script reads
a `detectors/` corpus that the published crate does not contain, and the published
`vyre` 0.7.2 crates differ from the pinned commit.

Each directory is a `git archive` of the exact pinned commit, limited to the
workspace manifest, license files, and the paths Cutokyo's build needs.

| Directory | Upstream                                | Commit                                                 | License           |
| --------- | --------------------------------------- | ------------------------------------------------------ | ----------------- |
| `keyhog/` | `github.com/santhreal/keyhog` (removed) | `058b28911fbe9db4b0957f13be003f5fb36eb1a4`, 2026-08-24 | MIT OR Apache-2.0 |
| `vyre/`   | `github.com/santhreal/vyre` (removed)   | `8be30afe43fb54e38965dd9e9ae46a1b39b824a2`, 2026-08-07 | MIT OR Apache-2.0 |

Exported paths:

- `keyhog/`: `Cargo.toml`, `LICENSE`, `LICENSE-APACHE`, `LICENSE-MIT`,
  `crates/core`, `crates/profile`, `crates/scanner`, `detectors` (read by the
  scanner build script).
- `vyre/`: `Cargo.toml`, `LICENSE-APACHE`, `LICENSE-MIT`, `vyre-core`,
  `vyre-driver`, `vyre-foundation`, `vyre-intrinsics`, `vyre-libs`, `vyre-lower`,
  `vyre-macros`, `vyre-primitives`, `vyre-spec`.

Edits after export:

- `keyhog/Cargo.toml`: the six `vyre` workspace dependencies point at
  `../vyre/<crate>` paths instead of the removed git repository. Versions are
  unchanged.
- `keyhog`: `serde_json` is `=1.0.157` instead of `=1.0.150` (RUSTSEC-2026-0649,
  RUSTSEC-2026-0650, RUSTSEC-2026-0659) and `url` is `=2.5.9` instead of `=2.5.8`
  (RUSTSEC-2026-0592).
- `keyhog` and `vyre`: `thiserror` is `=2.0.21` instead of `=2.0.19`, because
  `rusqlite` 0.43 needs at least 2.0.20. `tokio` is `=1.53.3` instead of
  `=1.53.1` (RUSTSEC-2026-0386) and `serde` is `=1.0.230` instead of the yanked
  `=1.0.229`.
- Upstream symlinks are replaced by copies of their targets at the same commit,
  because Git on Windows checks symlinks out as plain text files:
  `crates/scanner/rules` (was `../../rules`) and three files in
  `crates/core/rules` (were `../../../rules/<name>`). The
  `crates/core/detectors` symlink is removed; keyhog-core's build script falls
  back to the workspace `detectors/` directory it pointed at.
- `keyhog/crates/scanner/src/decode/pipeline/splice.rs`: overlapping decoded
  spans go into separate batches. Upstream spliced them into one, which ended the
  process on a quoted value holding several encoded runs.
- Every `tests/`, `benches/`, `examples/` and `fuzz/` directory is removed.
  Cargo does not need them to build a dependency, and keyhog's test contracts
  are mostly fake credentials. Secret scanning skips this tree
  (`.github/secret_scanning.yml`), because keyhog's `detectors/` rules carry
  fake example tokens as test vectors.

Workspace members that were not exported (keyhog's CLI, verifier
and sources; vyre's GPU drivers and tools) stay listed in the upstream manifests,
but Cutokyo never builds them. `keyhog-verifier` is only a dev-dependency of the
scanner, and the GPU drivers sit behind features Cutokyo does not enable.

The root `Cargo.toml` excludes `third_party` from the Cutokyo workspace, so
`cargo fmt`, `clippy` and tests cover only Cutokyo's own crates.
