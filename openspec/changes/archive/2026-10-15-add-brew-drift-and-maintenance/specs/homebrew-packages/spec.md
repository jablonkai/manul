# Spec Delta

## ADDED Requirements

### Requirement: Orphaned dependencies are removed by an opt-in step
A `brew-autoremove` step SHALL run `brew autoremove`. It SHALL be disabled by
default and SHALL be skipped with "Homebrew not installed" when `brew` is
missing. In dry-run it SHALL only report the command.

#### Scenario: Default run
- **WHEN** the config does not enable `brew-autoremove` and the user runs `manul`
- **THEN** `brew autoremove` does not run

#### Scenario: Enabled step
- **WHEN** the config sets `{ id = "brew-autoremove", enabled = true }`
- **THEN** a run executes `brew autoremove` and records its result in the summary

#### Scenario: Ordering relative to cache cleanup
- **WHEN** `brew-autoremove` and `brew-cleanup` both run with the default step order
- **THEN** `brew-autoremove` runs before `brew-cleanup`

### Requirement: Cask upgrade scope is configurable
`[brew] cask_upgrade` SHALL accept `"all"` (default) or `"configured"`; any
other value or type SHALL be rejected when the config loads. With `"all"`,
`brew-casks` SHALL upgrade every installed cask. With `"configured"`, it
SHALL upgrade only outdated casks listed in `[brew] casks`.

#### Scenario: Default scope
- **WHEN** `cask_upgrade` is unset and `brew-casks` runs
- **THEN** `brew upgrade --cask` runs without a package list

#### Scenario: Configured scope
- **WHEN** `cask_upgrade = "configured"`, `[brew] casks = ["docker"]` and both `docker` and `iterm2` are outdated
- **THEN** `brew upgrade --cask` runs with `docker` only and the summary lists only `docker`

#### Scenario: Nothing configured is outdated
- **WHEN** `cask_upgrade = "configured"` and no configured cask is outdated
- **THEN** no `brew upgrade` process runs and the summary reports no outdated casks

#### Scenario: Invalid value
- **WHEN** the config sets `cask_upgrade = "some"`
- **THEN** loading the config fails with an error naming `cask_upgrade` and the accepted values

### Requirement: Greedy cask upgrades are opt-in
`[brew] cask_greedy` SHALL be a bool, default `false`. When `true`,
`brew-casks` and `manul brew update cask PACKAGE` SHALL pass `--greedy` so
casks that update themselves are upgraded too. A non-bool value SHALL be
rejected when the config loads.

#### Scenario: Greedy enabled
- **WHEN** `cask_greedy = true` and `brew-casks` runs
- **THEN** the `brew upgrade --cask` invocation includes `--greedy`

#### Scenario: Default
- **WHEN** `cask_greedy` is unset
- **THEN** no cask upgrade invocation includes `--greedy`

#### Scenario: Wrong type
- **WHEN** the config sets `cask_greedy = "yes"`
- **THEN** loading the config fails with an error naming `cask_greedy`

### Requirement: Cask settings layer like other brew keys
`cask_upgrade` and `cask_greedy` SHALL follow normal config layering: a
later layer that sets a key overrides it, and one that omits it keeps the
earlier value. Setting them SHALL NOT clear any `[brew]` package list.

#### Scenario: Setting scope keeps casks
- **WHEN** one layer sets `[brew] casks = ["docker"]` and a later layer sets only `[brew] cask_upgrade = "configured"`
- **THEN** the effective config has `casks = ["docker"]` and scope `"configured"`

## MODIFIED Requirements

### Requirement: Cask upgrade dry-run describes its real scope
In dry-run, `brew-casks` SHALL describe the work by its configured scope:
"installed casks" when `cask_upgrade` is `"all"`, and "configured casks"
when it is `"configured"`. Greedy upgrades SHALL be marked as greedy.

#### Scenario: Dry-run label
- **WHEN** the user runs `manul -n --only brew-casks`
- **THEN** the summary item reads "installed casks"

#### Scenario: Dry-run label for configured scope
- **WHEN** `cask_upgrade = "configured"` and the user runs `manul -n --only brew-casks`
- **THEN** the summary item reads "configured casks"

#### Scenario: Dry-run label for greedy upgrades
- **WHEN** `cask_greedy = true` and the user runs `manul -n --only brew-casks`
- **THEN** the summary item reads "installed casks (greedy)"
