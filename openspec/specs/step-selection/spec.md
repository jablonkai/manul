# step-selection Specification

## Purpose

Defines how `--only`, `--skip`, positional step ids, step aliases and
configured step disables combine to decide which steps a `manul` run executes.

## Requirements

### Requirement: Skip wins over only
A step listed in `--skip`, directly or through an alias, SHALL NOT run, even
when it is also selected by `--only` or a positional step id.

#### Scenario: Step both selected and skipped
- **WHEN** the user runs `manul --only rust,sdk --skip sdk`
- **THEN** `rust` runs and `sdk` does not

#### Scenario: Alias skip overrides explicit selection
- **WHEN** the user runs `manul --only brew-doctor --skip brew`
- **THEN** `brew-doctor` does not run

### Requirement: Without a selection, configured disables apply
When neither `--only` nor positional step ids are given, every step SHALL run
except steps that are skipped or disabled in the config.

#### Scenario: Default run honors disabled steps
- **WHEN** the config disables `brew-cleanup` and the user runs `manul`
- **THEN** `brew-cleanup` does not run and enabled steps run

### Requirement: Individually named steps override configured disables
A step named individually in `--only` or as a positional step id SHALL run
even when it is disabled in the config, unless it is skipped.

#### Scenario: Explicit id runs a disabled step
- **WHEN** the config disables `brew-cleanup` and the user runs `manul --only brew-cleanup`
- **THEN** `brew-cleanup` runs

### Requirement: Alias-selected steps honor configured disables
A step selected only through an alias SHALL run only if it is enabled in the
config. If the same step is also named individually, the individual
selection applies.

#### Scenario: Alias does not force disabled steps
- **WHEN** `brew-casks`, `brew-cleanup` and `brew-doctor` are disabled and the user runs `manul --only brew`
- **THEN** the enabled `brew-*` steps run and the three disabled steps do not

#### Scenario: Alias plus explicit id
- **WHEN** `brew-cleanup` is disabled and the user runs `manul --only brew,brew-cleanup`
- **THEN** `brew-cleanup` runs along with the enabled `brew-*` steps

### Requirement: The brew alias covers all Homebrew steps
The `brew` step alias SHALL expand to every `brew-*` step: `brew-install`,
`brew-update`, `brew-upgrade`, `brew-casks`, `brew-mas`, `brew-vscode`,
`brew-whalebrew`, `brew-autoremove`, `brew-cleanup` and `brew-doctor`. Using
it SHALL NOT print a deprecation warning.

#### Scenario: Skip all Homebrew work
- **WHEN** the user runs `manul --skip brew`
- **THEN** no `brew-*` step runs and no deprecation warning is printed

#### Scenario: Alias honors the autoremove default
- **WHEN** `brew-autoremove` keeps its default disabled state and the user runs `manul --only brew`
- **THEN** `brew-autoremove` does not run

### Requirement: Unknown step ids are rejected
Every id in `--only`, `--skip` or positional arguments SHALL be a known step
id or alias; otherwise the run SHALL fail before any step runs.

#### Scenario: Typo in step id
- **WHEN** the user runs `manul --only brew-upgarde`
- **THEN** manul exits with an "unknown step id" error and runs nothing
