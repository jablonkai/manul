# CLAUDE.md

## Project

`manul` is a Rust CLI for updating developer tools and synchronizing agent
skills. It targets macOS primarily but pure logic and ordinary command dispatch
must remain portable.

## Required checks

```bash
cargo fmt -- --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo run -- --list
```

## Architecture

- `src/app/`: CLI entry (`mod.rs`), argument parsing (`cli.rs`), bootstrap
  (`bootstrap.rs`) and staged/pinned installers (`installer.rs`).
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

`config.local.toml` is embedded with `include_str!`; an installed binary must
not depend on repository files.

## Invariants

- A failed step records failure but does not prevent later steps from running.
- `--skip` wins over `--only`; an individually named step wins over its
  configured disable, while alias-selected steps (`brew`) honor it.
- `.manul.conf` is untrusted data and must never be sourced or executed.
- Package/repository/skill values must not become option injection.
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
