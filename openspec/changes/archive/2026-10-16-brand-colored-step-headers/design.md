# Design

## Context

All step headers come from `Runner::step(title)` (`src/runner.rs`), which
prints `▶ [n] {title}` via `style("1;36", ..)`. It receives only the title.
Callers: the registry loop in `src/app/mod.rs` (`step.title` from
`STEPS` in `src/app/steps/mod.rs`), the `--init` header, and the ad-hoc
headers in `src/app/commands/{agents,skills,project}.rs`. `Runner.color`
is already `stdout.is_terminal() && NO_COLOR unset`.

## Goals / Non-Goals

**Goals:**
- Exact brand hex as the single source of truth per step.
- Graceful 256-color fallback with no second table to maintain.

**Non-Goals:**
- Coloring the summary, result marks (`✓ ✗ ⊘ ➜`) or `--list` output.
- Light-background adaptation or contrast computation.
- User-configurable colors.

## Decisions

- **Color lives on `Step`.** Add `color: Option<Rgb>` to `Step` (with
  `Rgb(u8, u8, u8)` as a `const`-constructible type) and set it on every
  `STEPS` entry; `None` means the default cyan. Alternative — a separate
  `id → color` match — was rejected: it can silently miss a new step,
  while a struct field forces a decision at registration.
- **`Runner::step(title, color: Option<Rgb>)`.** Ad-hoc callers pass their
  color explicitly (`--init` and project hooks pass `None`; the skills and
  agents prune headers pass the Claude color). Shared brand constants live
  next to `Step` so `commands/` reuses them instead of repeating hex values.
- **Depth detected once.** `Runner::new` records `truecolor` from
  `COLORTERM` (`truecolor`/`24bit`, case-insensitive) alongside the
  existing `color` flag; detection is a pure function of the env value so
  it is unit-testable.
- **Hex → 256 conversion is a pure function** `ansi256(Rgb) -> u8`:
  map each channel to the 6×6×6 cube levels (0, 95, 135, 175, 215, 255)
  and also to the nearest grayscale ramp entry (232–255, 8 + 10k); return
  whichever has the smaller squared RGB distance. Standard xterm algorithm,
  no dependency. Alternative — storing a hand-picked 256 index per step —
  rejected as a second table that drifts.
- **Escape forms.** Truecolor `\x1b[1;38;2;R;G;Bm`, 256-color
  `\x1b[1;38;5;Nm`, default `\x1b[1;36m`; always reset with `\x1b[0m`.
  Header text is unchanged, so existing text assertions keep working.
- **No new crate.** Escape writing already lives in `Runner::style`; a
  color crate would add weight for ~30 lines of logic.

## Risks / Trade-offs

- [Some brand hexes are not officially published (App Store/Xcode via
  Simple Icons, SDKMAN sampled from its logo)] → table is centralized in
  `STEPS`; correcting a value is a one-line change.
- [Bright colors (`#FFFFFF`, `#FBB040`, `#2CFFAA`) are faint on light
  terminal backgrounds] → accepted; dark terminals are the primary target.
- [`COLORTERM` is not forwarded through some `ssh`/`tmux` setups] → falls
  back to the 256-color approximation, never to broken escapes.
- [Four similar blues (App Store, VS Code, Docker, Xcode)] → inherent to the
  brands; exact hexes still differ under truecolor.
