# Design

## Context

See proposal.md (Why) and the three spec deltas for required behavior.
Relevant current state:

- `Config::apply_brew` (`src/config/sections.rs`) runs every `[brew]` value
  through `strings()` and `valid_brew_package` before matching the key, so a
  scalar key (string enum or bool) would be rejected today.
- `brew_upgrade_args(casks)` (`src/app/steps/brew.rs`) returns a static argv
  shared by `brew-casks` and `package_argv(Update, "cask", …)` used by
  `manul brew update cask`.
- `brew-casks` already reuses the run's single `brew outdated` snapshot
  (`BrewOutdated::upgrade_items`), which is what makes a "configured" scope
  cheap.
- Steps are a static registry (`STEPS`, `BREW_ALIAS`) plus default
  enabled flags in `src/config/defaults.rs`; `merge_steps` fills steps a user
  config omits from the defaults, so a new default-disabled step stays
  disabled for existing configs.
- Listing helpers exist for inventory checks (`BrewInventory`,
  `parse_mas_ids`, `parse_vscode_extensions`) but discard what drift needs
  (mas app names, leaves-only formulae).
- `homebrew-packages` and `step-selection` main specs come from
  `fix-brew-step-consistency`, which is complete but not yet archived.

## Goals / Non-Goals

**Goals:**
- Drift reporting reuses the existing listing parsers and name
  normalization where possible; new parsing is pure and unit-tested.
- Cask scope/greedy are plain config fields consulted at argv-building time,
  with no new process invocations in the default (`"all"`, non-greedy) path.

**Non-Goals:**
- Auto-adopting drift into the config (the user runs the printed command).
- A drift step, JSON output, or drift for taps/Whalebrew.
- Removing unconfigured packages (only orphaned dependencies via
  `brew autoremove`).

## Decisions

1. **Scalar `[brew]` keys are handled before the string-list path.**
   `cask_upgrade` and `cask_greedy` are matched first in `apply_brew` and
   `continue`; everything else keeps the existing `strings()` +
   `valid_brew_package` pipeline. They are also excluded from the
   `packages`-conflict table and never clear package lists. Stored as a
   `CaskUpgradeScope { All, Configured }` enum and a `bool` on `Config`.
   *Alternative*: a separate `[brew.casks_policy]` table — rejected as more
   surface for two keys and inconsistent with `[cargo] update_all`.

2. **`brew_upgrade_args` takes the greedy flag.** Change it to build a
   `Vec` with `--greedy` appended for casks when enabled, and thread
   `config.brew_cask_greedy` into both `brew_upgrade` and the
   `manul brew update cask` path (`package_argv` gets the flag from its
   caller). Keeps a single source of cask argv.

3. **"Configured" scope filters the outdated snapshot.** With
   `Configured`, `brew_upgrade(true)` intersects the snapshot's outdated
   casks with `[brew] casks` by short, lower-cased name and passes the
   survivors as explicit `brew upgrade --cask … NAME…` arguments. Empty
   intersection → no process, summary "no outdated casks". If the snapshot
   is unavailable, fall back to passing all installed configured casks
   (from `BrewInventory`) so the scope is still honored; Homebrew no-ops on
   current ones. Pinned casks stay reported as pinned. Dry-run label comes
   from the scope (plus " (greedy)").
   *Alternative*: per-cask `brew upgrade` calls — rejected (N processes, and
   the previous change consolidated to one).

4. **Drift lives in `src/app/commands/brew.rs` as a `drift` action** parsed
   before the `install|update|uninstall` arity checks, with its pure logic
   (normalization, set difference, rendering) in a small `drift` module or
   functions with unit tests. Sources:
   - formulae: `brew leaves --installed-on-request` (excludes orphaned
     dependencies, which `brew-autoremove` handles, and dependencies);
   - casks: `brew list --cask`;
   - mas: `mas list`, parsed into `(id, name)` pairs (new parser alongside
     `parse_mas_ids`);
   - vscode: `code --list-extensions` via `parse_vscode_extensions`.
   *Alternative*: plain `brew leaves` — rejected because it also lists
   orphaned dependencies that were never requested.

5. **Alias resolution with one `brew info` call per kind.** Short-name
   matching misses configured aliases/renames (`python3`, `gnupg2`, old cask
   tokens). Only when formula (or cask) candidates remain after the cheap
   match, run one `brew info --json=v2 --formula` (or `--cask`) over those
   *candidates* and drop any whose `name`, `full_name`, `aliases`,
   `oldnames` (formulae) or `token`, `full_token`, `old_tokens` (casks)
   match a configured name. Querying the installed candidates rather than
   the configured entries means one stale config entry cannot fail the whole
   call. Failure degrades to the short-name result with a one-line note.
   Candidate names come from listing output, so anything failing
   `valid_brew_package` (e.g. a leading `-`) is never passed to `brew`.

6. **Output format.** Plain text grouped by kind header, one package per
   line padded to the longest name, followed by the adopt command; a
   trailing count line. Names failing `valid_brew_package`/`valid_mas_id`
   are printed without a command. Exit 0 when brew is available (drift is
   informational), non-zero only for usage errors or missing `brew`.

7. **`brew-autoremove` step** is a `simple_if("brew", "brew autoremove",
   "brew", &["autoremove"], "Homebrew not installed", true)` entry placed in
   `STEPS`, `BREW_ALIAS` and defaults immediately before `brew-cleanup`,
   default disabled. Removing dependencies before pruning caches lets
   cleanup also drop their downloads.

## Risks / Trade-offs

- [`brew leaves --installed-on-request` hides a formula the user installed
  as a dependency first and later relied on directly] → acceptable; it is
  still kept installed by its dependent, and `--installed-on-request` matches
  what users mean by "I installed this".
- [`brew autoremove` removes a formula a non-manul workflow needs] → step is
  opt-in and documented; it only removes dependencies nothing requires.
- [`cask_greedy` upgrades can restart or replace running self-updating apps]
  → default off; `--no-quit` stays in the argv.
- [Configured scope misses a cask configured under an alias] → same
  short-name normalization as `brew-install`; Homebrew reports its outdated
  casks by token, so aliases are rare for casks. Documented.
- [Spec deltas target capabilities not yet in `openspec/specs/`] → archive
  `fix-brew-step-consistency` before archiving this change.

## Migration Plan

No data migration. Existing configs get `brew-autoremove` disabled via
`merge_steps` defaults and keep current cask behavior (`"all"`, non-greedy).
Patch-version bump (0.3.x). Rollback = previous release; unknown keys in a
rolled-back binary would fail loading, so docs note the keys need this
version or newer.
