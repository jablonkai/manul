# Spec Delta

## MODIFIED Requirements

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
