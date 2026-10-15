# Tasks

## 1. Cask upgrade config keys

- [x] 1.1 Add `CaskUpgradeScope { All, Configured }` and `brew_cask_upgrade` / `brew_cask_greedy` fields to `Config` with defaults `All` / `false` in `src/config/defaults.rs`; verify `cargo test` default-config tests pass
- [x] 1.2 Parse `cask_upgrade` and `cask_greedy` in `apply_brew` before the string-list path, rejecting other values/types with errors naming the key and accepted values; add `sections.rs` tests for valid values, invalid string, wrong type, and layering that keeps `casks` (spec: "Cask settings layer like other brew keys")
- [x] 1.3 Document both keys in `src/config/template.rs`, `config.example.toml` and README `[brew]` section; verify `cargo test` template tests pass and `config.example.toml` still loads in its existing test

## 2. Cask upgrade behavior

- [x] 2.1 Make `brew_upgrade_args` append `--greedy` for casks when enabled and thread the flag through `brew_upgrade` and `package_argv(Update, "cask", …)`; add unit tests asserting argv with and without `--greedy` for both paths
- [x] 2.2 Implement the `Configured` scope in `brew_upgrade(true)`: intersect the outdated snapshot with configured casks by short lower-cased name, pass survivors explicitly, run nothing when empty, fall back to installed configured casks when the snapshot is unavailable; add tests for the intersection/empty/pinned cases using the pure helper
- [x] 2.3 Set dry-run labels "installed casks", "configured casks" and the " (greedy)" suffix; add tests matching the MODIFIED dry-run scenarios
- [x] 2.4 Update the README `brew-casks` row/notes to describe scope and greedy; verify by reading the rendered table row

## 3. brew-autoremove step

- [x] 3.1 Add `brew-autoremove` to `STEPS`, `BREW_ALIAS` and defaults (disabled) immediately before `brew-cleanup`, dispatching `simple_if(..., &["autoremove"], "Homebrew not installed", true)`; verify `cargo run -- --list` shows it before `brew-cleanup`
- [x] 3.2 Extend step tests: default run skips it, explicit `--only brew-autoremove` runs it, `--only brew` honors the disable, `--skip brew` covers it, and the existing alias-expansion test includes it
- [x] 3.3 Document the step in README step table, the `--only brew,brew-…` note, `config.example.toml` steps list and `template.rs`; verify `config.example.toml` still loads in its test

## 4. manul brew drift

- [x] 4.1 Add pure parsers: `mas list` → `(id, name)` pairs and `brew leaves` output → short lower-cased names; unit-test with sample outputs including tap-qualified and multi-word app names
- [x] 4.2 Add pure drift computation: configured sets per kind (short lower-cased, legacy untyped entries in both formula and cask sets, vscode ids without `@version`), set difference against installed, sorted output; unit-test each spec scenario (dependency excluded by input, tap-qualified match, legacy entry, case)
- [x] 4.3 Add alias resolution: when formula/cask candidates remain, one `brew info --json=v2` over configured formulae/casks, merging names/aliases/tokens/old_tokens into the configured sets; degrade with a note on failure; unit-test the JSON extraction with a fixture
- [x] 4.4 Add the rendering helper: grouped by kind, adopt command per line (`brew`, `cask`, `mas ID` with name, `vscode`), no command for names failing validation, "no drift" message and count line; unit-test output for each kind and the invalid-name case
- [x] 4.5 Wire `drift` into `brew_command` before the install/update/uninstall arity checks: reject extra args with usage, error non-zero when `brew` is missing, run `brew leaves --installed-on-request`, `brew list --cask`, `mas list`, `code --list-extensions`, skipping unavailable kinds with a reason; add a test that `drift cask` returns the usage error
- [x] 4.6 Add `brew drift` to the brew usage string and `src/app/cli.rs` help, and a README section on drift; verify `cargo run -- --help` shows it

## 5. Release and integration

- [x] 5.1 Bump the Cargo package patch version (0.3.86 → 0.3.87) and verify `Cargo.lock` updates
- [x] 5.2 Run `cargo fmt -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` and `cargo run -- --list`; all pass
- [x] 5.3 On a macOS machine with Homebrew, run `cargo run -- brew drift` and `cargo run -- -n --only brew-casks,brew-autoremove`; verify output matches the specs

## Workflow follow-up

- Archive `fix-brew-step-consistency` before archiving this change, since the `homebrew-packages` and `step-selection` deltas modify requirements it introduces.
- Archive this change after review.
