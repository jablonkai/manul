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

- `src/app.rs`: CLI parsing, ordered step registry, subcommands, bootstrap and
  effectful operations.
- `src/config.rs`: compiled defaults plus strict user TOML layering.
- `src/projects.rs`: project registry and the non-executing `.manul.conf`
  literal parser.
- `src/runner.rs`: dry-run, command execution, failure accumulation and
  summaries.
- `src/skills.rs`: skill validation, deduplication, grouping and agent mapping.

`config.local.toml` is embedded with `include_str!`; an installed binary must
not depend on repository files.

## Invariants

- A failed step records failure but does not prevent later steps from running.
- `--skip` wins over `--only`; explicit selection wins over configured skips.
- `.manul.conf` is untrusted data and must never be sourced or executed.
- Package/repository/skill values must not become option injection.
- Remote installer scripts are staged, optionally SHA-256 pinned,
  syntax-checked, then executed. Flutter also requires its manifest checksum.
- Brew config is saved only after successful install/uninstall.
- `cleanup` remains opt-in and deletes only explicit paths beneath the user's
  home directory.
- User-facing behavior changes require a Cargo package patch-version bump unless
  the maintainer explicitly requests a major/minor change.
