# manul

`manul` (named after the Pallas's cat) is a bash tool that updates the dev toolchain on this machine and keeps agent skills in sync — globally and per project. Each step is visually separated; failures in one step do not abort the rest. It ships and installs as a single file: the source modules in `src/` are assembled into `manul.sh` by `./build.sh`.

## Setup

To make it available from anywhere in your terminal:

```bash
cp manul.sh /usr/local/bin/manul
chmod +x /usr/local/bin/manul
```

Then run it from any directory:

```bash
manul                 # run all default steps
manul --list          # list steps
manul --only skills   # run selected steps
manul cleanup         # run the destructive cache-cleanup step explicitly
```

The `claude-md` and `agents` steps sync the global Claude instruction file (`~/.claude/CLAUDE.md`) and the custom subagents (`~/.claude/agents/`) from the source repository configured in `SOURCE_REPO` (default: `jablonkai/agent-tools`).

## Configuration

`manul` ships with embedded defaults and layers configuration on top of them (in order of increasing precedence):

1. **Embedded defaults** in the script — the full skill catalog, step parameters, and init package lists.
2. **User config** at `~/.config/manul/config.toml` — TOML keys override the defaults (`skill_targets`, `enabled_groups`, `skip_steps`, …; `[brew]` separately lists taps, formulae, and casks to keep installed; `[skill_groups]` replaces or defines a group, `[skill_groups_extra]` extends one). Parsed by a built-in bash 3.2 parser supporting strings, string arrays, and comments. Create and open it with `manul config`; a legacy `config.sh` is no longer loaded (manul warns until it is migrated). A fully commented example covering every key is in [`config.example.toml`](config.example.toml).
3. **Project config** `.manul.conf` in a project root — see per-project skills below.
4. **CLI flags** (`--only`/`--skip`) — highest precedence; an explicitly requested step runs even if `SKIP_STEPS` disables it.

The script must stay **bash 3.2 compatible** — `manul init` runs on a fresh Mac before Homebrew installs a newer bash.

The default `brew-install` step keeps explicitly configured Homebrew taps,
formulae, and casks installed without relying on similarly named commands in
`PATH`:

```toml
[brew]
taps = ["tw93/tap"]
brews = ["jq", "ffmpeg", "tw93/tap/mole"]
casks = ["visual-studio-code", "docker"]
```

It installs taps first, then uses the explicit `--formula` or `--cask` type,
and only installs missing entries. Use `manul --only brew-install` to run just
this check, or `--skip brew-install` to omit it from a normal run. Formulae and
casks can also be managed without manually editing TOML; `manul` detects the
installed package type when it saves the config:

```bash
manul brew install jq
manul brew install visual-studio-code
manul brew uninstall jq
```

A failed Homebrew command never changes the config. Packages that are already
installed can still be added, and packages already absent can still be removed
from the managed lists. The former `[brew].packages` key remains readable for
migration and is rewritten into typed lists the next time a brew subcommand
saves the config. The run summary groups newly installed entries and
already-present entries into one line each; the Homebrew upgrade summary lists
the packages whose installed versions actually changed.

Homebrew maintenance is split into independently selectable steps:

| Step | Default | Behavior |
|---|---|---|
| `brew-update` | yes | Runs `brew update --verbose`, then displays `brew outdated --verbose`. |
| `brew-upgrade` | yes | Upgrades formulae with targeted confirmation and suppresses implicit cleanup. Pinned formulae keep Homebrew's normal behavior. |
| `brew-casks` | opt-in | Upgrades ordinary outdated casks without greedy matching or automatically quitting running apps, and suppresses implicit cleanup. |
| `brew-cleanup` | opt-in | Runs the separate `brew cleanup --prune=all` operation. |
| `brew-doctor` | opt-in | Runs `brew doctor` as a diagnostic step. Homebrew describes its warnings as guidance; they do not affect ordinary update or upgrade steps. |

Select any step positionally or through `--only`, and omit it through `--skip`
or `skip_steps` in the user config. The deprecated explicit `brew` alias expands
to `brew-update`, `brew-upgrade`, `brew-casks`, and `brew-cleanup` for positional,
`--only`, and `--skip` use; it prints a migration warning. It does not include
`brew-doctor`.

## Development

`manul.sh` is a **generated file** — don't edit it directly. The source lives in `src/`, split into modules that `./build.sh` concatenates (in filename order) into `manul.sh`, which stays committed so the single-file install and the `self` step keep working. CI fails when the committed `manul.sh` is stale.

| Module | Contents |
|---|---|
| `src/00-config.sh` | `MANUL_VERSION`, embedded defaults (skill groups, step parameters), user-config loading |
| `src/10-resolve.sh` | skill-group resolution (`resolve_skills`) |
| `src/20-ui.sh` | colors, step registry, the `run`/`skip` step runner |
| `src/30-steps.sh` | tool-update steps (`self`, `brew`, `android`, … `skills`) |
| `src/40-projects.sh` | project registry, `.manul.conf` validation/loading, `projects` step |
| `src/50-sync.sh` | `agents` and `claude-md` sync steps |
| `src/60-maintenance.sh` | `cleanup`, `mo-clean`, `mo-optimize`, `macos` steps |
| `src/70-init.sh` | `init` bootstrap and its installers |
| `src/80-cli.sh` | `--help`/`--list`, `config` and `project` subcommands |
| `src/90-main.sh` | argument parsing, step dispatch, summary |

## Skill groups

Skills are organized into named groups so machines and projects install only what they need. All skills install via the [skills.sh](https://skills.sh) CLI. Entries are prefixed by source: `"gh:REPO|SKILL_PATH"` (any GitHub skills repo) or `"android:NAME"` (a skill from the `android/skills` repo, selected by name).

| Group | Contents |
|-------|----------|
| `base` | anthropics/skills, jablonkai/agent-tools, github/awesome-copilot, makenotion/skills, microsoft/playwright-cli, upstash/context7 |
| `kmp` | chrisbanes/skills (Compose + Kotlin) |
| `android` | android/skills (adaptive, navigation-3, r8-analyzer, …) |
| `flutter` | flutter/skills + dart-lang/skills |
| `firebase` | firebase/agent-skills |
| `obsidian` | kepano/obsidian-skills |
| `genai` | PicsArt/gen-ai-skills |
| `video` | heygen-com/hyperframes |

`ENABLED_GROUPS` in the user config picks which groups the global `skills`/`android-skills` steps install (default: all of them). Custom groups can be defined in the user config (`SKILL_GROUP_web=(…)` + `GROUP_IDS+=(web)`).

## Per-project skills

A project can declare the skill groups it needs in a `.manul.conf` at its root (safe to commit):

```bash
SKILL_GROUPS=(flutter firebase)
#EXTRA_SKILLS=("gh:owner/repo|skills/my-skill" "android:adaptive")
#TARGETS=(claude-code agents)   # .claude/skills and .agents/skills (default)
```

`TARGETS` are passed to skills.sh as `--agent` names for both `gh:` and `android:` skills; skills.sh maps `agents` (and the global `common`) onto its shared `universal` skills directory.

Manage the project registry with:

```bash
manul project init    # create .manul.conf template + register the project
manul project add     # register an existing .manul.conf project
manul project list
manul project remove
```

The `projects` step of a normal `manul` run (or `manul --only projects`) refreshes the local skills of every registered project. Running `manul` inside a project containing a `.manul.conf` auto-registers it.

## Bootstrapping a new machine

On a fresh machine, run the `init` bootstrap subcommand to install the whole toolchain from scratch, then fall through to a normal update:

```bash
manul init
```

It idempotently installs the Xcode Command Line Tools, Homebrew, git, the configured init formulas and casks (node, pipx, uv, `gh`, `mo`, the agent CLIs — `claude`, `copilot`, `codex`, `agy`, `cursor`, `opencode`, `kilo`, `kiro` — and `rtk`, whose hooks it wires into the agents), plus every tap, formula, and cask listed in `[brew]`. It also installs the Android CLI (plus `android init` and the configured Android SDK packages), `gen-ai`, `ctx7`, `playwright-cli`, `markitdown`, Flutter (manual install), and SDKMAN. The trailing `sdk` step then installs and warms up the Kotlin toolchain via SDKMAN's `kotlintoolchain` candidate. Tools already present are skipped, so re-running `init` on a provisioned machine is safe. At the end it prints a reminder listing the tools that still need an interactive login (the installers don't sign you in).

## Security notes

`manul init` fetches and executes four remote installer scripts, and downloads the Flutter SDK archive. These are accepted as deliberate trust decisions:

| Installer | Domain | Notes |
|-----------|--------|-------|
| Homebrew | `raw.githubusercontent.com/Homebrew/install` | Left as the upstream-recommended `curl \| bash` one-liner (industry standard). Not pinnable. |
| Android CLI | `dl.google.com` | Downloaded to a temp file; `bash -n` syntax-checked before execution. Pinnable as `android`. |
| gen-ai CLI | `picsart.com` | Downloaded to a temp file; `bash -n` syntax-checked before execution. Pinnable as `gen-ai`. |
| SDKMAN | `get.sdkman.io` | Downloaded to a temp file; `bash -n` syntax-checked before execution. Pinnable as `sdkman`. |
| Flutter SDK | `storage.googleapis.com/flutter_infra_release` | Zip (not a script) downloaded to a temp dir; SHA-256 always verified against the release manifest's `sha256` before extraction. Additionally pinnable as `flutter`. |

By default none of these installers are pinned to a specific version or checksum. The three staged installers and the Flutter SDK zip can optionally be pinned to an expected SHA-256 via `pin_sha256` in `~/.config/manul/config.toml` (empty by default — no pin configured means no behavior change):

```toml
pin_sha256 = [
  "android|<sha256>",
  "gen-ai|<sha256>",
  "sdkman|<sha256>",
  "flutter|<sha256>",
]
```

If a downloaded script's checksum doesn't match its pin, the installer aborts before executing anything. To capture the current SHA of an installer (e.g. SDKMAN — the Android CLI script differs per OS/arch, so hash the one for your platform):

```bash
curl -fsSL https://get.sdkman.io | shasum -a 256
```

Upstreams update these scripts regularly, so a pin trades freshness for reproducibility: refresh the SHA when an installer legitimately changes. The Homebrew one-liner is not staged via a temp file, so it can't be pinned this way.

Beyond `init`, three steps fetch and install remote content on every default invocation of `manul` (not just once, like the `init` installers above):

| Step | Domain | Notes |
|------|--------|-------|
| `self` | `api.github.com` (`jablonkai/manul`) | Fetches `manul.sh` and overwrites the installed `/usr/local/bin/manul`; `bash -n` syntax-checked, not pinned to a version/checksum. The highest-frequency unpinned remote-code-replacement in the tool. |
| `agents` | `api.github.com` (`SOURCE_REPO`) | Overwrites `~/.claude/agents/*.md` with custom subagent definitions. |
| `claude-md` | `api.github.com` (`SOURCE_REPO`) | Overwrites `~/.claude/CLAUDE.md`, the global instruction file. Content goes directly into Claude Code's instruction context. |

None of these are pinned to a specific version or checksum either. Skip them per-run with `manul --skip self,agents,claude-md` (or add them to `SKIP_STEPS` in `.manul.conf`) if you don't want remote content installed automatically.

## Versioning and releases

`manul` follows [semver](https://semver.org). The single source of truth is `MANUL_VERSION` in `src/00-config.sh` (shown by `manul --version`); bump it in any PR that changes user-facing behavior. Each release is marked by an annotated git tag `vX.Y.Z` matching `MANUL_VERSION`, created by a maintainer when the corresponding commit lands on `main`. Tags let you pin `MANUL_REPO` in the `self` step to a specific version instead of tracking `main`.

## Migrating from update-all

`manul` replaces the old `update-all` script that used to live in [jablonkai/agent-tools](https://github.com/jablonkai/agent-tools); a thin deprecation shim remains there that forwards all arguments to `manul`.

## Verification

```bash
./build.sh                                  # assemble manul.sh from src/ (runs both syntax gates)
git diff --exit-code manul.sh               # committed manul.sh matches src/ (CI enforces this)
shellcheck manul.sh build.sh                # lint
bats tests/                                 # test suite
./manul.sh -l                               # list steps
```

## License

MIT — see [LICENSE](LICENSE).
