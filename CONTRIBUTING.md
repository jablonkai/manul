# Contributing

Project conventions and invariants are in [AGENTS.md](AGENTS.md).

## Code layout

The crate is split by responsibility:

| Module | Responsibility |
|---|---|
| `app/` | CLI dispatch (`mod.rs`), argument parsing (`cli.rs`), `init` bootstrap, downloads (`download.rs`), the pinned installer trust boundary (`installer.rs`) and `manul pins` (`pins.rs`) |
| `app/steps/` | ordered step registry and selection (`mod.rs`), one file per step family (brew, flutter, xcode, cargo, npm, uv, chezmoi, self-update, …) |
| `app/commands/` | `config`, `brew`, `project`, `agents prune`, `skills prune` and `self rollback` subcommands |
| `config/` | embedded defaults, strict TOML layering (`load.rs`, `sections.rs`), legacy recovery, value validation, user template |
| `projects.rs` | safe `.manul.conf` parser and project registry |
| `runner.rs` | dry-run, command execution, failure collection, summary |
| `skills.rs` | skill validation, resolution, grouping and target mapping |

## Checks

Required checks:

```bash
cargo fmt -- --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo run -- --list
```

To build without installing:

```bash
cargo build --release
./target/release/manul --list
```

To run a single test:

```bash
cargo test --lib <name_substring>          # unit tests in src/
cargo test --test cli <module>::<name>     # end-to-end tests in tests/cli/
```

The CLI tests in `tests/cli/` run the built binary against a temporary `HOME`
and fake tools on `PATH`. `init` normally puts `/opt/homebrew/bin`,
`/usr/local/bin`, `/home/linuxbrew/.linuxbrew/bin` and `~/.linuxbrew/bin` ahead
of `PATH`; the tests set the private
`MANUL_INIT_SYSTEM_PATH` (a `PATH`-style list, empty for none) to replace those
directories, so host tools are never reached.

The Cargo package version is the single version source and releases use matching
`vX.Y.Z` tags.

## Releasing

1. Bump `version` in `Cargo.toml` (patch/minor/major per the change) and land it
   through the normal PR flow.
2. Once merged to `main`, the `Auto release` workflow
   (`.github/workflows/tag.yml`) checks whether `v<version>` from `Cargo.toml`
   already exists. If it does not, it calls the `Release` workflow, which
   creates the tag on that commit together with the GitHub Release. Only the
   current version is released; older untagged versions are not backfilled. A
   failed release leaves no tag, so the next push to `main` or a manual
   `workflow_dispatch` of `Auto release` retries it. When `CI` on `main` or
   the release failed only because GitHub had no free runner, the
   `Retry unacquired runners` workflow (`.github/workflows/retry.yml`) re-runs
   those jobs until one is found, up to 12 attempts, as long as the commit is
   still the tip of `main`. Real failures are never re-run.

   A release can still be cut by hand by pushing a tag that exactly matches the
   `version` in `Cargo.toml` (`git tag -a vX.Y.Z -m "vX.Y.Z" && git push
   origin vX.Y.Z`); a mismatch fails the release before anything is published.
3. The `Release` workflow (`.github/workflows/release.yml`) waits for the `CI`
   run on `main` for the released commit (`cargo fmt -- --check`,
   `cargo clippy --all-targets -- -D warnings`, `cargo test`,
   `cargo run -- --list` on Linux and macOS) and requires it to have succeeded
   instead of rebuilding it, then builds release binaries for
   macOS and Linux, and publishes them with `sha256` checksum files as a
   non-draft, non-prerelease GitHub Release. Any failed check or a
   tag/version mismatch stops the workflow before a release is created. An
   existing release is never replaced: `gh release create` fails if the tag
   already has one, so delete that release first to re-publish it.
