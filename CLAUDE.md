# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project

`manul` is a Rust CLI for updating developer tools and synchronizing agent
skills. It targets macOS primarily but pure logic and ordinary command dispatch
must remain portable (CI runs on Linux and macOS; MSRV is `rust-version` in
`Cargo.toml`).

## Required checks

```bash
cargo fmt -- --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo run -- --list
```

CI runs the same with `--locked`. Single tests:

```bash
cargo test --lib <name_substring>          # unit tests in src/
cargo test --test cli <module>::<name>     # end-to-end tests (tests/cli/)
```

## Architecture

- `src/app/`: CLI entry (`mod.rs`), argument parsing (`cli.rs`), bootstrap
  (`bootstrap.rs`), downloads and SHA-256 helpers (`download.rs`) and
  staged/pinned installers (`installer.rs`, `pins.rs`).
- `src/app/steps/`: ordered step registry (`mod.rs`) and one module per step
  family; `src/app/commands/`: `config`, `brew`, `project`, `agents`, `skills`
  and `self rollback` subcommands.
- `src/config/`: compiled defaults plus strict user TOML layering, split into
  loading, per-section parsing, legacy recovery, validation and template.
- `src/projects.rs`: project registry and the non-executing `.manul.conf`
  literal parser.
- `src/runner.rs`: dry-run, command execution, failure accumulation and
  summaries.
- `src/skills.rs`: skill validation, deduplication, grouping and agent mapping.

Adding a step touches five places: a `Step` entry in `STEPS` and a matching arm
in `App::run_step` (both in `src/app/steps/mod.rs`), an entry in
`default_steps()` (`src/config/defaults.rs`), which sets the real execution
order and default enablement, the mirrored list in `config.example.toml`, and
README's `## Steps` section. A step missing from the configured list runs after
all listed ones.

`config.local.toml` is embedded with `include_str!` (`src/config/defaults.rs`);
an installed binary must not depend on repository files.

## Tests

- `tests/cli/` is one integration-test binary (`main.rs`) that runs the built
  `manul` against a fresh temporary `HOME` per command and fake tools on
  `PATH`; host tools must never be reached. `MANUL_INIT_SYSTEM_PATH` replaces
  the Homebrew directories `init` would otherwise prepend to `PATH`.
- Write fake tools in `tests/cli/` with `make_executable` (`main.rs`), never
  with `fs::write`: on Linux a freshly written file can fail to run with "Text
  file busy" while another test thread forks.
- Unit tests that mutate `PATH` or other process-global env must hold
  `PATH_ENV_LOCK` from `src/app/test_support.rs`.

## Invariants

- A failed step records failure but does not prevent later steps from running.
- `--skip` wins over `--only`; an individually named step wins over its
  configured disable, while alias-selected steps (`brew`) honor it.
- `.manul.conf` is untrusted data and must never be sourced or executed.
- Package/repository/skill values must not become option injection.
- A project skill directory that contains any symlink, or resolves outside the
  project or into its `.git`, is refused, because `gh` writes through links.
- The skill tree hash (`tree_hash` in `src/app/steps/skill_records.rs`) must
  stay stable; a change makes every recorded skill look edited.
- Remote installer scripts are staged, optionally SHA-256 pinned,
  syntax-checked, then executed. Flutter also requires its manifest checksum.
- Brew config is saved only after successful install/uninstall.
- `cleanup` remains opt-in and deletes only explicit paths beneath the user's
  home directory.
- User-facing behavior changes require a Cargo package patch-version bump unless
  the maintainer explicitly requests a major/minor change.
- User-facing changes also add an entry to `CHANGELOG.md` under a heading for the
  version they bump to; there is no `Unreleased` section, because merging a
  version bump releases it.

## Release and specs

- The `Cargo.toml` version is the single version source. Merging a new version
  to `main` makes `.github/workflows/tag.yml` create the `vX.Y.Z` tag and
  GitHub Release automatically; don't tag by hand.
- `.github/workflows/retry.yml` re-runs `main` CI and release jobs that never
  got a hosted runner (mostly macOS); real failures are not re-run.
- Bump `toml` (reads the config) and `toml_edit` (writes it) together, so both
  accept the same TOML version.
- `openspec/specs/` holds behavior specs (step selection, step output,
  Homebrew packages/drift); larger changes go through the OpenSpec workflow
  (`/opsx:*` commands) in `openspec/changes/`.
