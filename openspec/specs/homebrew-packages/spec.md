# homebrew-packages Specification

## Purpose

Defines how manul installs, updates and removes the Homebrew-managed packages
listed in `[brew]` (taps, formulae, casks, Mac App Store apps, VS Code
extensions, Whalebrew images) and how it reports them.

## Requirements

### Requirement: Mac App Store entries are numeric ids
Every `[brew] mas` config entry and every `manul brew ... mas PACKAGE`
argument SHALL be a non-empty string of ASCII digits; anything else SHALL be
rejected before any command runs.

#### Scenario: App name instead of id in config
- **WHEN** the user config sets `[brew] mas = ["Xcode"]`
- **THEN** loading the config fails with an error naming the invalid `mas` entry

#### Scenario: Valid id
- **WHEN** the user config sets `[brew] mas = ["497799835"]`
- **THEN** the config loads and `brew-install` checks that id against `mas list`

### Requirement: Entries are validated by kind
Every `[brew]` config entry and `manul brew` argument SHALL be checked for its
kind before any command runs, and rejected otherwise: formulae and casks
without `:`, `..` or empty path segments; taps as `USER/REPO`; VS Code
extensions as `publisher.name[@version]` and never a `.vsix` file; Whalebrew
images as image references without a URL scheme or `..`.

#### Scenario: Local extension file
- **WHEN** the config sets `[brew] vscode = ["../../evil.vsix"]`
- **THEN** loading the config fails and `code` does not run

#### Scenario: Registry with a port
- **WHEN** the config sets `[brew] whalebrew = ["localhost:5000/tools/wget:1.0"]`
- **THEN** the config loads

### Requirement: Tap installed-check is case-insensitive
`brew-install` SHALL treat a configured tap as installed when `brew tap`
lists it under any letter case.

#### Scenario: Mixed-case tap
- **WHEN** the config lists `User/Tap` and `brew tap` prints `user/tap`
- **THEN** `brew-install` reports the tap as already installed and does not run `brew tap`

### Requirement: Taps are managed by manul brew
`manul brew install tap USER/REPO` SHALL run `brew tap USER/REPO` and, on
success, add it to `[brew] taps`. `manul brew uninstall tap USER/REPO` SHALL
run `brew untap USER/REPO` when tapped and, on success, remove it from
`[brew] taps`. Tap names SHALL have exactly one `/`. `update` SHALL reject
the `tap` type.

#### Scenario: Add a tap
- **WHEN** the user runs `manul brew install --tap tw93/tap`
- **THEN** `brew tap tw93/tap` runs and `tw93/tap` is saved in `[brew] taps`

#### Scenario: Untap fails
- **WHEN** `brew untap` exits non-zero
- **THEN** the config is not changed and manul exits non-zero

#### Scenario: Tap listing fails on uninstall
- **WHEN** the user runs `manul brew uninstall tap tw93/tap` and `brew tap` exits non-zero
- **THEN** `brew untap` does not run, the config is not changed and manul exits non-zero

#### Scenario: Malformed tap
- **WHEN** the user runs `manul brew install tap tw93/tap/mole`
- **THEN** manul rejects the tap name without running `brew`

### Requirement: Outdated packages are queried once per run
A run SHALL query `brew outdated` at most once. `brew-update` SHALL print the
outdated formulae and casks (pinned ones marked), and `brew-upgrade` and
`brew-casks` SHALL reuse that result for their summaries. Dry-run SHALL NOT
query.

#### Scenario: Full run
- **WHEN** `brew-update`, `brew-upgrade` and `brew-casks` all run
- **THEN** `brew outdated` is invoked exactly once

#### Scenario: Nothing outdated
- **WHEN** the query succeeds and lists no unpinned outdated formula or cask
- **THEN** `brew-upgrade` or `brew-casks` runs no `brew upgrade` and the summary reports nothing outdated

#### Scenario: Upgrade without update
- **WHEN** only `brew-upgrade` runs
- **THEN** it queries `brew outdated` itself, once

### Requirement: Companion listings are queried once per run
A run SHALL query each of `mas list`, `code --list-extensions` and
`whalebrew list` at most once, unless `brew-install` installed an item of
that kind in between or the earlier listing failed.

#### Scenario: Nothing to install
- **WHEN** `brew-install` and `brew-mas` run and every configured app is installed
- **THEN** `mas list` is invoked exactly once

### Requirement: Pinned formulae are reported as pinned
Outdated pinned formulae SHALL appear in the final summary as pinned and not
upgraded, and SHALL NOT be listed as upgraded. They SHALL be marked as
skipped, not failed, when the upgrade of other packages fails.

#### Scenario: One pinned, one outdated
- **WHEN** `jq` is outdated and pinned and `ffmpeg` is outdated
- **THEN** the summary lists `ffmpeg` as upgraded and `jq` as pinned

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

### Requirement: VS Code extensions update in one invocation
`brew-vscode` SHALL update all installed configured extensions with a single
`code` invocation, passing `--install-extension ID` per extension and
`--force` once.

#### Scenario: Two extensions
- **WHEN** two configured extensions are installed
- **THEN** exactly one `code` process runs, with both ids, and the summary lists both

#### Scenario: Nothing installed
- **WHEN** no configured extension is installed
- **THEN** no `code` process runs and each is skipped as not installed

### Requirement: Pinned VS Code extensions need their exact version
`brew-install` and `manul brew install vscode ID@VERSION` SHALL treat an
extension pinned as `ID@VERSION` as installed only when that version is
installed. An unpinned entry, or the `@prerelease` channel, SHALL match any
installed version, as SHALL updates and uninstalls.

#### Scenario: Other version installed
- **WHEN** `pub.ext` 2.0.0 is installed and `[brew] vscode` lists `pub.ext@1.2.3`
- **THEN** `brew-install` runs `code --install-extension pub.ext@1.2.3`

### Requirement: Whalebrew updates require a running Docker daemon
`brew-whalebrew` SHALL check once that the Docker daemon is reachable
(`docker info`) and, if not, record a single skip with that reason instead
of pulling images.

#### Scenario: Docker not running
- **WHEN** `docker info` exits non-zero
- **THEN** `brew-whalebrew` records one skip "Docker daemon not running" and runs no `docker pull`

### Requirement: A failed installed listing is a failure for updates
When `mas list`, `code --list-extensions` or `whalebrew list` fails,
`brew-mas`, `brew-vscode` and `brew-whalebrew` SHALL record one failure
instead of skipping entries as not installed, and `manul brew update` SHALL
report that the installed state is unknown and exit non-zero.

#### Scenario: Broken mas
- **WHEN** `mas list` exits non-zero and an app id is configured
- **THEN** `brew-mas` records a failure and runs no `mas update`

### Requirement: Mac App Store updates use the supported mas verb
`brew-mas` and `manul brew update mas ID` SHALL invoke the per-app update
subcommand supported by current `mas` releases.

#### Scenario: Update one app
- **WHEN** `brew-mas` runs with an installed configured id
- **THEN** manul runs `mas` with the supported update subcommand and that id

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
- **WHEN** `cask_upgrade` is unset, a cask is outdated and `brew-casks` runs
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
casks that update themselves are upgraded too, and the run's `brew outdated`
query SHALL pass it so those casks are listed. A non-bool value SHALL be
rejected when the config loads.

#### Scenario: Greedy enabled
- **WHEN** `cask_greedy = true`, a cask is outdated and `brew-casks` runs
- **THEN** the `brew upgrade --cask` invocation includes `--greedy`

#### Scenario: Greedy with configured scope
- **WHEN** `cask_greedy = true`, `cask_upgrade = "configured"` and a configured self-updating cask is outdated
- **THEN** `brew outdated` runs with `--greedy` and `brew-casks` upgrades that cask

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
