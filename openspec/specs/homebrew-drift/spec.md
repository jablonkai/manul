# homebrew-drift Specification

## Purpose

Lets users see which Homebrew-managed packages are installed on the machine
but missing from the `[brew]` config, so the config can be brought back in
line with reality.

## Requirements

### Requirement: Drift command reports unconfigured packages
`manul brew drift` SHALL list installed packages that are not in the
effective `[brew]` config, grouped by kind: formulae, casks, Mac App Store
apps, VS Code extensions, taps and Whalebrew images. It SHALL be read-only: it SHALL NOT install,
remove or upgrade anything and SHALL NOT write the config.

#### Scenario: Unconfigured cask
- **WHEN** `brew list --cask` includes `iterm2` and `[brew] casks` does not
- **THEN** `manul brew drift` lists `iterm2` under casks

#### Scenario: Config is not modified
- **WHEN** the user runs `manul brew drift` and drift exists
- **THEN** the user config file is unchanged afterwards

#### Scenario: No drift
- **WHEN** every installed package of every kind is configured
- **THEN** manul prints that no drift was found and exits 0

### Requirement: Only top-level formulae count as drift
Formula drift SHALL consider only formulae installed on request that no
other installed formula depends on. Dependencies SHALL NOT be reported.

#### Scenario: Dependency of a configured formula
- **WHEN** `ffmpeg` is configured and its dependency `x264` is installed
- **THEN** `x264` is not reported

#### Scenario: Manually installed formula
- **WHEN** the user ran `brew install htop` and `htop` is not configured
- **THEN** `htop` is reported under formulae

### Requirement: Drift matching ignores tap prefixes and case
An installed package SHALL count as configured when its short name matches
the short name of a configured entry of the same kind, case-insensitively,
or the name Homebrew resolves that entry's alias to. Legacy untyped `[brew]`
entries SHALL count as configured for both formulae and casks.

#### Scenario: Tap-qualified config entry
- **WHEN** the config lists `tw93/tap/mole` and `brew leaves` prints `mole`
- **THEN** `mole` is not reported

#### Scenario: Configured alias
- **WHEN** the config lists `python3` and `brew leaves` prints `python@3.13`, which `python3` aliases
- **THEN** `python@3.13` is not reported

#### Scenario: Legacy untyped entry
- **WHEN** `[brew] unresolved_packages` contains `docker` and the `docker` cask is installed
- **THEN** `docker` is not reported

### Requirement: Packages installed by manul init count as configured
The PACKAGE part of each `init_brew_formulas` entry SHALL count as a
configured formula, and of each `init_brew_casks` entry as a configured
cask, matched the same way as `[brew]` entries.

#### Scenario: Init-managed cask
- **WHEN** `init_brew_casks` contains `codex|codex` and the `codex` cask is installed but not in `[brew] casks`
- **THEN** `codex` is not reported

#### Scenario: Tap-qualified init formula
- **WHEN** `init_brew_formulas` contains `mo|tw93/tap/mole` and `brew leaves` prints `mole`
- **THEN** `mole` is not reported

### Requirement: Drift output suggests the adopt command
Each reported package SHALL be printed with the `manul brew install TYPE
PACKAGE` command that adds it to the config. Mac App Store apps SHALL show
the numeric id in the command and the app name beside it. A package whose
name manul would reject SHALL be listed without a command.

#### Scenario: Mac App Store app
- **WHEN** `mas list` reports `497799835 Xcode` and that id is not configured
- **THEN** drift prints `Xcode` with `manul brew install mas 497799835`

#### Scenario: Formula
- **WHEN** formula `htop` is reported
- **THEN** its line includes `manul brew install brew htop`

### Requirement: Missing tools skip their kind
When the tool that lists a kind (`brew`, `mas`, `code` or `whalebrew`) is not installed or
its listing fails, drift SHALL print that the kind was skipped with the
reason and SHALL still report the other kinds. The command SHALL exit
non-zero only when `brew` itself is unavailable.

#### Scenario: VS Code not installed
- **WHEN** `code` is not on PATH
- **THEN** drift reports the other kinds and notes that VS Code extensions were skipped

#### Scenario: No drift but a kind was skipped
- **WHEN** a kind was skipped and the checked kinds have no drift
- **THEN** drift says that only the checked kinds have no drift and exits 0

#### Scenario: Homebrew not installed
- **WHEN** `brew` is not on PATH
- **THEN** `manul brew drift` prints an error and exits non-zero

### Requirement: Drift covers taps and Whalebrew images
Drift SHALL report taps missing from `[brew] taps`, compared
case-insensitively, and Whalebrew images missing from `[brew] whalebrew`,
compared exactly. `homebrew/core` and `homebrew/cask` SHALL NOT be reported,
nor SHALL the tap of a tap-qualified formula or cask entry.

#### Scenario: Unconfigured tap
- **WHEN** `me/tools` is tapped and no `[brew]` entry names it
- **THEN** drift prints it with `manul brew install tap me/tools`

#### Scenario: Tap of a configured formula
- **WHEN** `tw93/tap` is tapped and `[brew] brews` lists `tw93/tap/mole`
- **THEN** `tw93/tap` is not reported

#### Scenario: Unconfigured image
- **WHEN** `whalebrew list` prints image `whalebrew/wget` and the config lacks it
- **THEN** drift prints it with `manul brew install whalebrew whalebrew/wget`

### Requirement: Drift is a command, not a step
Drift SHALL be available only as `manul brew drift`; no step id SHALL run
it, and `manul brew drift` SHALL reject extra arguments.

#### Scenario: Extra argument
- **WHEN** the user runs `manul brew drift cask`
- **THEN** manul prints the brew usage and exits non-zero without querying packages
