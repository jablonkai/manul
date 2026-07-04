# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

`manul` is a single-file bash tool that updates the dev toolchain on a Mac and syncs agent skills globally and per project. It ships as one file: modules in `src/` are assembled into `manul.sh` by `./build.sh`.

## Critical constraints

- **`manul.sh` is generated — never edit it directly.** Edit the module in `src/`, run `./build.sh`, and commit both. CI fails if the committed `manul.sh` is stale.
- **Bash 3.2 compatibility is mandatory** (`manul init` runs on a fresh Mac's `/bin/bash` before Homebrew installs a newer bash). No associative arrays, no `${var,,}`, no `readarray`, etc. `build.sh` runs `/bin/bash -n` as a gate when present; CI enforces it on macOS.
- Bump `MANUL_VERSION` in `src/00-config.sh` in any PR that changes user-facing behavior (semver; releases are annotated `vX.Y.Z` tags). **Only bump the patch version automatically; never change major or minor unless the user explicitly asks.**

## Commands

```bash
./build.sh                        # assemble manul.sh from src/ (runs both syntax gates)
git diff --exit-code manul.sh     # verify committed manul.sh matches src/ (CI enforces)
shellcheck manul.sh build.sh      # lint
bats tests/                       # run test suite
bats tests/ -f "resolve_skills"   # run tests matching a name filter
./manul.sh -l                     # smoke test: list steps
```

CI (`.github/workflows/ci.yml`): Linux job does build-freshness + `bash -n` + shellcheck; macOS job does `/bin/bash -n` (the bash 3.2 gate) + bats.

## Architecture

`build.sh` concatenates `src/[0-9][0-9]-*.sh` in filename order (stripping per-module shebangs), so the `NN-` prefix is the load order and later modules may use anything defined earlier:

- `00-config.sh` — `MANUL_VERSION`, embedded defaults (skill groups, step parameters), user-config loading
- `10-resolve.sh` — skill-group resolution (`resolve_skills`)
- `20-ui.sh` — colors, the `STEPS` registry, the `run`/`skip` step runner
- `30-steps.sh` — tool-update steps (`self`, `brew`, `android`, … `skills`)
- `40-projects.sh` — project registry, `.manul.conf` validation/loading, `projects` step
- `50-sync.sh` — `agents` and `claude-md` sync steps
- `60-maintenance.sh` — `cleanup`, `mo-clean`, `mo-optimize`, `macos` steps
- `70-init.sh` — `init` bootstrap and its installers
- `80-cli.sh` — `--help`/`--list`, `config` and `project` subcommands
- `90-main.sh` — argument parsing, step dispatch, summary

### Step registry and dynamic dispatch

`STEPS` in `src/20-ui.sh` is an ordered list of `"ID|COLOR_VAR|TITLE"` entries. Each ID dispatches to a function `do_<id>` (hyphens → underscores), invoked dynamically from the main loop. To add a step: write `do_<id>` in the appropriate module and add a `STEPS` entry. This dynamic dispatch is why `.shellcheckrc` disables SC2034/SC2317/SC2329 — don't "fix" those by deleting seemingly unused functions/variables.

Steps run via `run`/`skip` in `20-ui.sh`; a failing step records a failure but does not abort the rest.

### Configuration layering

In order of increasing precedence:
1. Embedded defaults in `00-config.sh` (skill catalog `SKILL_GROUP_*` arrays, step parameters)
2. User config `~/.config/manul/config.toml` — parsed by `load_user_config_toml` in `00-config.sh` (a bash 3.2 TOML-subset parser: strings, string arrays, comments, `[skill_groups]`/`[skill_groups_extra]` tables). Keys map onto the default variables (`skill_targets` → `SKILL_TARGETS`, `pin_sha256` → `MANUL_PIN_SHA256`); unknown keys are hard errors — extend the whitelist in `_toml_apply` when adding a knob
3. Project `.manul.conf` — **untrusted input**: `validate_project_config` (in `40-projects.sh`) rejects anything but literal array assignments before sourcing; keep that property when touching project-config code
4. CLI flags (`--only`/`--skip`); an explicitly requested step runs even if `SKIP_STEPS` disables it

Skill entries are prefixed by installer type: `"gh:REPO|SKILL_PATH"` or `"android:NAME"`.

### Tests

`tests/manul.bats` sources `manul.sh` with `MANUL_LIB_ONLY=1` (guard at the top of `90-main.sh`) so only function definitions load, with `MANUL_CONFIG_DIR` pointed at a temp dir. Two quirks:
- manul defines its own `run()` which shadows bats' `run` — tests use the local `capture()` helper instead.
- Functions defined after the `MANUL_LIB_ONLY` guard (e.g. `add_csv`, `should_run`) are extracted with `sed` and `eval`'d in `setup()`; if you move/rename those, update the test setup.

Tests cover the pure resolution/registry logic; steps that touch the network or system are not exercised by bats.

### Security-sensitive areas

`init` installers and the `self`/`agents`/`claude-md` steps fetch and execute or install remote content (see README "Security notes"). Staged installers are `bash -n` syntax-checked and optionally SHA-256 pinned via `MANUL_PIN_SHA256`. Preserve the download-to-temp-file → verify → execute pattern when modifying installers.
