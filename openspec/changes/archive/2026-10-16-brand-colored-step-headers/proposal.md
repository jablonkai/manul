# Proposal

## Why

Every step header (`▶ [n] Title`) is printed in the same bold cyan, so in a
long run it is hard to see at a glance which product a block of output belongs
to. Coloring each header with the product's own brand color makes the output
scannable without changing its structure.

## What Changes

- Each step header line is printed in the official brand color of the product
  the step belongs to (e.g. Homebrew steps in Homebrew amber, npm in npm red),
  still bold, with the whole line colored as today.
- Brand colors are exact 24-bit hex values. When the terminal advertises
  truecolor (`COLORTERM=truecolor` or `24bit`) they are emitted as 24-bit
  escapes; otherwise the nearest 256-color palette entry is emitted.
- Where a product's official color is near-black (unreadable on a dark
  terminal), the product's documented lighter/secondary brand color is used
  instead (GitHub → white, Rust → `#DEA584`, Flutter → light blue, etc.).
- Steps with no product brand, or whose product has no usable official color
  (`self`, `Init`, `cleanup`, `macos`, `chezmoi`, Mole `mo-*`, CleanMyMac
  `cleanmymac-*`, project hooks), keep today's bold cyan.
- Color stays disabled under `NO_COLOR` or when stdout is not a terminal;
  the header text is unchanged in every mode.
- Cargo package patch-version bump (user-facing output change).

## Capabilities

### New Capabilities
- `step-output`: how step headers are rendered — numbering/title line, the
  per-product brand color, color-depth selection and when color is disabled.

### Modified Capabilities

(none — `step-selection` governs which steps run, not how they are printed)

## Impact

- `src/runner.rs`: `Runner::step` takes an optional color; truecolor detection
  and hex → 256-color conversion.
- `src/app/steps/mod.rs`: `Step` gains a brand color for each registry entry.
- `src/app/mod.rs`, `src/app/commands/{agents,skills,project}.rs`: ad-hoc
  headers pass their color (or none).
- `README.md`: note on brand-colored headers and `COLORTERM`.
- `Cargo.toml` / `Cargo.lock`: patch bump.
- No new dependencies.
