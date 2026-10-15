# step-output Specification

## Purpose

Defines how manul announces each step it runs: the numbered header line, the
product brand color it is printed in, and when color is used at all.

## Requirements

### Requirement: Numbered step header
Before running a step, manul SHALL print a header consisting of a separator line, a line `▶ [n] <title>` where `n` counts the headers printed so far in this process starting at 1, and a closing separator line. The header text SHALL be identical whether or not color is enabled.

#### Scenario: Header text without color
- **WHEN** the first selected step is `brew-update` and color is disabled
- **THEN** the header line is exactly `▶ [1] Homebrew: refresh metadata and show outdated packages` with no escape sequences

### Requirement: Brand color per step
When color is enabled, the header line SHALL be printed bold in the brand color assigned to the step's product, per the brand color table. Every step of the same product SHALL use the same color.

#### Scenario: Homebrew steps share a color
- **WHEN** `brew-upgrade` and `brew-doctor` both run with color enabled
- **THEN** both header lines are printed bold in `#FBB040`

#### Scenario: Distinct products differ
- **WHEN** `npm-tools` and `uv-tools` run with color enabled
- **THEN** the `npm-tools` header is printed in `#CB3837` and the `uv-tools` header in `#DE5FE9`

### Requirement: Brand color table
Each step's color SHALL be its product's official brand color, or the product's documented lighter brand color when the official one is near-black or too dark for a dark terminal.

#### Scenario: Assigned colors
- **WHEN** a step from the table below runs with color enabled
- **THEN** its header is printed in the listed color

| Steps | Color |
|---|---|
| `brew-install`, `brew-update`, `brew-upgrade`, `brew-casks`, `brew-autoremove`, `brew-cleanup`, `brew-doctor` | `#FBB040` |
| `brew-mas` | `#0D96F6` |
| `brew-vscode` | `#007ACC` |
| `brew-whalebrew` | `#1D63ED` |
| `android`, `android-skills` | `#3DDC84` |
| `flutter` | `#16B9FD` |
| `sdk` | `#FB2127` |
| `xcode` | `#147EFB` |
| `rust`, `cargo-tools` | `#DEA584` |
| `npm-tools` | `#CB3837` |
| `uv-tools` | `#DE5FE9` |
| `pipx` | `#2CFFAA` |
| `mise-projects` | `#ED9FBC` |
| `gh-ext` | `#FFFFFF` |
| `skills`, `projects`, `agents`, `claude-md`, and the skills/agents prune headers | `#D97757` |

#### Scenario: Dark official color replaced
- **WHEN** `gh-ext` runs with color enabled
- **THEN** its header is printed in `#FFFFFF`, not GitHub's near-black `#181717`

#### Scenario: Prune header follows its product
- **WHEN** `manul skills prune` prints its header with color enabled
- **THEN** the header is printed in `#D97757`

### Requirement: Default color for unbranded steps
Steps without a product brand color SHALL be printed in bold cyan (ANSI 36). This covers `self`, `chezmoi`, `cleanup`, `mo-*`, `cleanmymac-*`, `macos`, the `--init` header and the project hooks header.

#### Scenario: Unbranded step
- **WHEN** `mo-clean` runs with color enabled
- **THEN** its header is printed in bold ANSI cyan, as before this change

### Requirement: Color depth selection
When color is enabled and the environment variable `COLORTERM` equals `truecolor` or `24bit` (case-insensitive), brand colors SHALL be emitted as 24-bit RGB escapes. Otherwise each brand color SHALL be emitted as the nearest entry of the 256-color palette, derived from the same hex value.

#### Scenario: Truecolor terminal
- **WHEN** `COLORTERM=truecolor` and `npm-tools` runs with color enabled
- **THEN** the header uses the escape `ESC[1;38;2;203;56;55m`

#### Scenario: Terminal without truecolor
- **WHEN** `COLORTERM` is unset and `npm-tools` runs with color enabled
- **THEN** the header uses a `ESC[1;38;5;<n>m` escape whose palette entry `n` is the closest 256-color match to `#CB3837`

### Requirement: Color disabled
Step headers SHALL contain no escape sequences when `NO_COLOR` is set or stdout is not a terminal, regardless of `COLORTERM`.

#### Scenario: NO_COLOR overrides truecolor
- **WHEN** `NO_COLOR=1` and `COLORTERM=truecolor` are both set
- **THEN** every step header is plain text
