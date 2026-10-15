# Proposal

## Why

A review of the Homebrew steps found no runtime breakage, but several
inconsistencies make the behavior surprising or wasteful: the `brew` alias
covers only four of the nine `brew-*` steps (so `--skip brew` still installs
and updates mas/VS Code/Whalebrew entries, while `--only brew` force-runs the
default-disabled `brew-casks` and `brew cleanup --prune=all`), invalid `mas`
entries fail on every run, and some checks repeat work or fail noisily.

## What Changes

- **BREAKING (selection semantics)**: the `brew` alias is no longer
  deprecated (no warning) and expands to all nine `brew-*` steps.
  `--skip brew` skips all of them. `--only brew` selects all of them but
  honors configured disables; only a step named individually overrides its
  configured disable. CLI parsing keeps the origin (explicit vs.
  alias-expanded) of each selected step. The CLAUDE.md invariant "explicit
  selection wins over configured skips" is clarified accordingly.
- Dry-run label of `brew-casks` no longer says "configured casks";
  `brew upgrade --cask` upgrades all installed casks.
- `[brew] mas` entries must be numeric App Store ids; config loading rejects
  anything else (e.g. `"Xcode"`).
- `brew outdated` runs once per run instead of in both `brew-update` and
  `brew-upgrade`.
- Tap installed-check compares case-insensitively, so `User/Tap` is not
  re-tapped every run.
- `manul brew install|uninstall tap USER/REPO` manages `[brew] taps`.
- VS Code extension updates run as a single `code` invocation with multiple
  `--install-extension ... --force` arguments.
- `brew-whalebrew` checks that the Docker daemon is reachable (`docker info`)
  once and skips with a reason instead of failing per image.
- Pinned formulae listed by `brew outdated` are shown as pinned, not
  "Upgraded", in the summary.
- Verify whether current `mas` uses `update` or `upgrade` for per-app updates
  and use the supported verb.
- Cargo patch-version bump.

## Capabilities

### New Capabilities
- `step-selection`: how `--only`, `--skip`, aliases and configured disables
  combine to decide which steps run.
- `homebrew-packages`: the `brew-*` steps and `manul brew` command —
  install/update/upgrade of taps, formulae, casks, mas apps, VS Code
  extensions and Whalebrew images, and their summary reporting.

### Modified Capabilities
<!-- none: no specs exist yet -->

## Impact

- `src/app/cli.rs` (`expand_alias`, selection state), `src/app/steps/mod.rs`
  (`BREW_ALIAS`, `should_run`, `brew-update` dispatch).
- `src/app/steps/brew.rs` (inventory, upgrade, extra-update paths),
  `src/runner.rs` (brew summary kinds for pinned items).
- `src/app/commands/brew.rs` (tap kind), `src/config/sections.rs` /
  `src/config/validate.rs` (mas id validation).
- `CLAUDE.md` invariant wording, README / `config.example.toml` where the
  `brew` alias and `manul brew` usage are documented; tests for each item.
