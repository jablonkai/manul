# Tasks

## 1. Step selection and the brew alias

- [x] 1.1 Track alias origin in `Options` (`only_from_alias`) in `src/app/cli.rs`, drop the deprecation warning, and extend `BREW_ALIAS` to all nine `brew-*` ids; verify with cli.rs unit tests that `--only brew,brew-cleanup` marks `brew-cleanup` as explicit and `--skip brew` expands to nine ids
- [x] 1.2 Add the `alias_only` argument to `should_run` and pass it from `src/app/mod.rs`; verify with unit tests for every step-selection scenario (skip wins, alias honors disables, explicit overrides)
- [x] 1.3 Add CLI tests in `tests/cli/general.rs`: `manul -n --only brew` with default config runs no `brew-casks`/`brew-cleanup`/`brew-doctor` and prints no warning; `manul -n --skip brew` runs no `brew-*` step
- [x] 1.4 Update README (alias paragraph near the steps table), `manul --help` text if it mentions the alias, and the CLAUDE.md invariant to "individually named steps win over configured disables; alias-selected steps honor them"; verify with `rg -n "deprecated" README.md src/app/cli.rs` showing no brew-alias deprecation

## 2. Config and `manul brew` validation

- [x] 2.1 Add `valid_mas_id` and use it for `[brew] mas` in `apply_brew` and for the `mas` type in `brew_command`; verify with config unit tests (`"Xcode"` rejected, `"497799835"` accepted) and a CLI test for `manul brew install mas Xcode`
- [x] 2.2 Add the `tap` type to `manul brew` (install -> `brew tap`, uninstall -> `brew untap`, update rejected, exactly one `/`), with config add/remove/contains on `brew_taps` and case-insensitive matching; verify with CLI tests against the fake `brew` for add, failed untap (config unchanged) and malformed name
- [x] 2.3 Make the `brew-install` tap check case-insensitive in `BrewInventory`; verify with a unit test (`User/Tap` vs `user/tap`) and a CLI test that no `brew tap` runs
- [x] 2.4 Document `tap` in the `manul brew` usage string, README `manul brew` section and the mas-id rule in `config.example.toml`; verify `cargo run -- --help` shows `tap`

## 3. Outdated snapshot and summaries

- [x] 3.1 Add the lazily loaded `brew outdated --json=v2` snapshot on `App` with a defensive parser; verify with unit tests on sample JSON (pinned formula, cask, malformed input -> unavailable)
- [x] 3.2 Switch `brew-update` to load and print the snapshot (with an ok/failed result, no query in dry-run) and make `brew-upgrade`/`brew-casks` reuse it; verify with a CLI test whose fake `brew` counts `outdated` invocations and asserts exactly one per full run
- [x] 3.3 Add `BrewSummaryKind::Pinned` and group pinned formulae there; verify with a CLI summary test (`jq` pinned, `ffmpeg` upgraded)
- [x] 3.4 Change the `brew-casks` dry-run item to "installed casks"; verify with the existing dry-run summary test updated

## 4. Companion tools

- [x] 4.1 Batch VS Code updates into one `code` invocation; verify by updating `dedicated_steps_update_configured_mas_vscode_and_whalebrew_packages` to assert a single `code` call with both ids and `--force` once
- [x] 4.2 Add the `docker info` daemon check to `brew-whalebrew`; verify with a CLI test where the fake `docker info` fails and no `docker pull` runs
- [x] 4.3 Check `mas help` for the per-app update verb (resolving the design's open question) and update `package_argv(Update, "mas")` if needed; verify the mas update CLI test matches the chosen verb

## 5. Release

- [x] 5.1 Bump the Cargo patch version (0.3.85 -> 0.3.86) and verify the required checks pass: `cargo fmt -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo run -- --list`
