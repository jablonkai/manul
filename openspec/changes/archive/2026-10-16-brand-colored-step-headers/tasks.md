# Tasks

## 1. Color rendering in the runner

- [x] 1.1 Add an `Rgb(u8, u8, u8)` type and a pure `ansi256(Rgb) -> u8` (xterm cube + grayscale ramp, nearest by squared distance) in `src/runner.rs`; verify with unit tests for exact cube colors (e.g. `#FF0000` → 196), a gray (`#808080` → 244) and `#CB3837`
- [x] 1.2 Add pure truecolor detection from a `COLORTERM` value (`truecolor`/`24bit`, case-insensitive) and store it in `Runner` next to `color`; verify with unit tests for set, unset, mixed-case and unrelated values
- [x] 1.3 Change `Runner::step` to `step(title, color: Option<Rgb>)` emitting `1;38;2;R;G;B`, `1;38;5;N` or the default `1;36`, and plain text when color is off; factor the escape choice into a testable function and verify each of the three forms plus the plain-text case in unit tests

## 2. Brand colors on steps

- [x] 2.1 Add `color: Option<Rgb>` to `Step` and named brand constants in `src/app/steps/mod.rs`; set every `STEPS` entry per the `step-output` brand color table (`None` for `self`, `chezmoi`, `cleanup`, `mo-*`, `cleanmymac-*`, `macos`); verify `cargo build` succeeds
- [x] 2.2 Add a unit test asserting the table: every Homebrew step shares `#FBB040`, `gh-ext` is `#FFFFFF`, the listed unbranded ids are `None`, and every other id has a color; verify `cargo test` passes
- [x] 2.3 Pass `step.color` from the registry loop in `src/app/mod.rs`, `None` for the `--init` header and `commands/project.rs`, and the Claude constant from `commands/skills.rs` and `commands/agents.rs`; verify `cargo clippy --all-targets -- -D warnings` is clean

## 3. Docs and release

- [x] 3.1 Update `README.md` next to the `NO_COLOR` note to describe brand-colored step headers and the `COLORTERM` truecolor/256-color behavior; verify the section reads correctly
- [x] 3.2 Bump the Cargo package patch version (0.3.87 → 0.3.88) and refresh `Cargo.lock`; verify `cargo build` updates the lockfile entry

## 4. Integration check

- [x] 4.1 Run the required checks (`cargo fmt -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo run -- --list`) and a dry run in a truecolor terminal, with `COLORTERM` unset, and with `NO_COLOR=1`; verify headers show brand colors, the 256 fallback and plain text respectively
