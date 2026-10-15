# Proposal

## Why

manul installs what the config lists, but nothing shows packages installed
outside the config, orphaned dependencies are never removed, and cask
upgrades always cover every installed cask while skipping self-updating
ones. These gaps make the `[brew]` config drift from reality over time.

## What Changes

- New `manul brew drift` command (report only, no step): lists packages that
  are installed but not in the config — formulae from `brew leaves` (so
  dependencies are not reported), casks from `brew list --cask`, mas apps
  and VS Code extensions — grouped by kind, with the `manul brew install`
  command to adopt each.
- New opt-in `brew-autoremove` step (default disabled, like `brew-cleanup`)
  running `brew autoremove`; part of the `brew` alias.
- New `[brew] cask_upgrade = "all" | "configured"` (default `"all"`, current
  behavior). `"configured"` upgrades only casks listed in `[brew] casks`.
- New `[brew] cask_greedy = false`; when true, cask upgrades pass `--greedy`
  so `auto_updates` casks are upgraded too.
- Config template, README and `config.example.toml` document the new keys,
  step and command.
- Out of scope: Whalebrew deprecation, and drift for taps or Whalebrew
  images.

## Capabilities

### New Capabilities
- `homebrew-drift`: detecting and reporting installed packages that are not
  in the `[brew]` config.

### Modified Capabilities
- `homebrew-packages`: adds the `brew-autoremove` step and the cask upgrade
  scope/greedy settings. Depends on `fix-brew-step-consistency`, which
  introduces this capability; archive that change first.
- `step-selection`: the `brew` alias also expands to `brew-autoremove`.

## Impact

- `src/app/commands/brew.rs` (`drift` subcommand), `src/app/cli.rs` usage.
- `src/app/steps/mod.rs` (new step, `BREW_ALIAS`), `src/app/steps/brew.rs`
  (cask upgrade scope/greedy), `src/config/defaults.rs`,
  `src/config/sections.rs`, `src/config/template.rs`.
- Docs: README, `config.example.toml`. Cargo patch-version bump.
