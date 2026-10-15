# Design

## Context

See proposal.md for motivation and the specs for required behavior.

- `src/app/cli.rs` flattens aliases in `expand_alias`, so `Options.only`
  loses whether an id came from `brew` or was typed. `should_run(id, only,
  skip, configured_disabled)` (`src/app/steps/mod.rs`) ignores
  `configured_disabled` whenever `only` is non-empty.
- `brew outdated` runs three times per full run: `brew outdated --verbose`
  as a runner command in the `brew-update` dispatch, then
  `brew_outdated(casks)` (`--quiet`) in each of `brew-upgrade` and
  `brew-casks`, only to label summary items.
- `Runner::command_capture` merges stdout and stderr, which is unsafe for
  JSON parsing.
- CLI tests in `tests/cli/brew.rs` run against fake `brew`/`mas`/`code`/
  `whalebrew`/`docker` scripts on `PATH`.

## Goals / Non-Goals

**Goals:**
- Track selection origin without changing how `--only`/`--skip` are typed.
- One shared outdated snapshot, which also supplies pinned state.

**Non-Goals:**
- Changing which casks `brew upgrade --cask` touches (that is
  `add-brew-drift-and-maintenance`).
- Removing Whalebrew support.

## Decisions

### Selection origin
`Options` gets `only_from_alias: BTreeSet<String>`: ids added to `only` by
alias expansion and never named individually. `should_run` gains an
`alias_only: bool` argument: with a non-empty `only`, a selected step runs
when `!configured_disabled || !alias_only`. Skip still checks first.
`BREW_ALIAS` lists all nine `brew-*` ids; the deprecation warning is removed.
- Alternative: a `Selection` enum per id. More types for one bit; rejected.

### Outdated snapshot
`App` gets `brew_outdated: Option<OutdatedSnapshot>` loaded lazily by
`brew outdated --json=v2` via `std::process::Command` (stdout only), parsed
with `serde_json` (already a dependency) into formulae `{name, pinned}` and
cask names. `brew-update` loads it right after `brew update`, prints
`name installed -> current [pinned]` lines and records one result labelled
`brew outdated` (ok, or failed if the query fails). `brew-upgrade` and
`brew-casks` call the same loader, so the query happens at most once. On
query failure, summaries fall back to today's "(package list unavailable)"
text. Dry-run never loads it. A small `Runner` method to record an ok result
without running a command is added if no existing API fits.
- Alternative: keep `brew outdated --verbose` visible and share only the
  summary query. Still two calls and no pinned state; rejected.

### Pinned reporting
New `BrewSummaryKind::Pinned` rendered as "Brew pinned (not upgraded)";
`brew-upgrade` groups pinned formulae there and the rest under `Upgraded`.

### mas id validation
New `valid_mas_id` in `src/config/validate.rs`; `apply_brew` uses it for the
`mas` key, and `brew_command` uses it for `mas` instead of
`valid_brew_package`.

### Taps in `manul brew`
`tap` joins the accepted types. `package_argv` gains `(Uninstall, "tap") =>
brew untap`. `config_contains`/`config_add`/`config_remove` handle
`brew_taps`; `same_package` compares taps case-insensitively. A tap must
match `valid_brew_package` and contain exactly one `/`. `update tap` is a
usage error. `BrewInventory::contains("tap")` compares lowercased.

### VS Code batch
`brew_extra_update("vscode")` collects installed ids and runs one
`code --install-extension A --install-extension B --force`, grouping all ids
under one `Upgraded` summary entry. `package_argv(Update, "vscode")` stays
for the single-package `manul brew update`.

### Whalebrew daemon check
After the `docker` CLI check, `brew-whalebrew` runs `docker info` (output
discarded); on failure it records one skip "Docker daemon not running".

### Cask dry-run label
"configured casks" becomes "installed casks".

## Risks / Trade-offs

- [Selection change surprises `--only brew` users who relied on forced
  cleanup] → documented in README and the release notes; `--only
  brew,brew-cleanup` restores it.
- [One `code` call fails as a unit] → the failure names the step; per-id
  retry via `manul brew update vscode ID` remains.
- [`brew outdated --json=v2` shape change] → parse defensively; fall back to
  "(package list unavailable)".

## Resolved Questions

- mas per-app update verb: the mas 7.0.0 README lists `update [<id>…]` as the
  command and `upgrade` as its alias, so `package_argv(Update, "mas")` keeps
  `mas update <id>`.
