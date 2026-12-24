# manul

`manul` is a native Rust CLI that updates developer tooling and keeps agent
skills synchronized globally and per project. Steps run in a stable order,
failures are collected instead of aborting the remaining work, and destructive
cache cleanup remains opt-in. Notable changes per release are listed in
[CHANGELOG.md](CHANGELOG.md).

## Install

Each GitHub Release publishes prebuilt binaries for macOS (Apple silicon and
Intel) and Linux (x86_64) with a `.sha256` checksum file next to each. Install
one to the default `manul_install_path`, `/usr/local/bin/manul`:

```bash
asset=manul-aarch64-apple-darwin   # Intel Mac: manul-x86_64-apple-darwin
                                   # Linux: manul-x86_64-unknown-linux-gnu
gh release download --repo jablonkai/manul --pattern "$asset*"
shasum -a 256 -c "$asset.sha256"
sudo install -m 755 "$asset" /usr/local/bin/manul
```

To build from source instead, manul requires Rust 1.89 or newer
(`rust-version` in `Cargo.toml`):

```bash
cargo install --locked --path .
```

`cargo install` puts the binary in `~/.cargo/bin/manul`, not at the default
`manul_install_path`. The `self` step only updates the binary that is running
from `manul_install_path`, so otherwise it is always skipped (`running …, not
installed …`). Point it at the Cargo location in your user config:

```toml
manul_install_path = "~/.cargo/bin/manul"
```

Or build without installing:

```bash
cargo build --release
./target/release/manul --list
```

Common commands:

```bash
manul                         # run all default steps
manul --only skills,projects  # run selected steps
manul --skip self,agents      # omit selected steps
manul --dry-run cleanup       # preview an opt-in cleanup
manul init                    # bootstrap tools, then run the normal update
```

### Options and subcommands

```text
manul [options] [step-id ...]
```

| Option | Effect |
|---|---|
| `-h`, `--help` | Print usage and the ordered step list. |
| `-V`, `--version` | Print the version. |
| `-l`, `--list` | Print the ordered step ids; config-disabled steps are marked `(skipped by config)`. |
| `-n`, `--dry-run` | Print commands instead of running them. |
| `-o`, `--only IDS` | Run only these comma-separated step ids (also `--only=IDS`; repeatable). Bare step ids work the same. |
| `-s`, `--skip IDS` | Omit these step ids (also `--skip=IDS`; repeatable). `--skip` wins over `--only`. |
| `--` | Treat every following argument as a step id. |

Unknown options and step ids are errors. Explicitly selected steps run even
when the config disables them.

| Subcommand | Effect |
|---|---|
| `init [--chezmoi-repo REPO]` | Bootstrap missing tools, then run the normal update. |
| `config [--path \| --check]` | Create and edit the user config, print its path, or validate it. |
| `brew install\|update\|uninstall [--]TYPE PACKAGE` | Manage a configured Homebrew/companion package. |
| `brew drift` | Report installed packages missing from `[brew]`. |
| `project add\|remove\|init [PATH]` | Manage the project registry. |
| `project list` | List registered projects. |
| `project prune [-n]` | Unregister projects whose directory is missing. |
| `project refresh [-n] [PATH]` | Install and update a registered project's skills. |
| `project hooks [-n] [--all \| PATH]` | Install pre-commit hooks in registered projects. |
| `pins` | Print current SHA-256 checksums for `pin_sha256`. |
| `agents prune [-n]` | Remove orphaned synced agents. |
| `skills prune [-n]` | Remove orphaned global skills. |
| `self rollback [-n]` | Restore the binary kept by the last self-update. |

Environment variables:

- `MANUL_CONFIG_DIR`: absolute directory that replaces `~/.config/manul`
  (user config, project registry and sync records). A relative value is an
  error; an empty value is ignored.
- `NO_COLOR`: disables colored output (color is also off when stdout is not a
  terminal).
- `COLORTERM`: when `truecolor` or `24bit`, step headers use each product's
  exact brand color (e.g. Homebrew amber, npm red); otherwise the nearest
  256-color palette entry. Steps without a product brand stay cyan.
- `VISUAL`, `EDITOR`: editor command `manul config` opens the user config
  with, in that order of precedence, falling back to `vi`; an empty value
  counts as unset. The value is split on whitespace (e.g. `code --wait`) and
  run without a shell.

## Configuration

Defaults are compiled into the binary from `config.local.toml`. User overrides
live at `~/.config/manul/config.toml`; run `manul config` to create and edit it,
or `manul config --path` to print the path. Unknown keys, sections, and wrong
value types are errors.

`manul config --check` validates without opening an editor or running steps,
for example in a dotfiles CI job: the config file (or the built-in defaults
when there is none), step ids, unknown groups and conflicting entries among the
global skills, and the `.manul.conf` of every registered project. It prints
each problem to stderr and exits 1 if there is any; registered projects whose
directory is missing are only warned about. It never writes anything.

```toml
steps = [
  { id = "self", enabled = true },
  { id = "brew-install", enabled = true },
  { id = "brew-update", enabled = true },
  { id = "brew-upgrade", enabled = true },
  { id = "brew-cleanup", enabled = false },
  { id = "brew-doctor", enabled = false },
]
enabled_groups = ["base", "kmp", "android", "flutter"]

[brew]
taps = ["tw93/tap"]
brews = ["jq", "ffmpeg", "mas", "whalebrew", "tw93/tap/mole"]
casks = ["visual-studio-code", "docker"]
mas = ["497799835"]
vscode = ["editorconfig.editorconfig"]
whalebrew = ["whalebrew/wget"]

[skill_groups]
web = ["owner/repo|skills/react-skill"]
pinned = ["owner/repo|skills/stable-skill@v1.2.0"]

[skill_groups_extra]
base = ["owner/repo|skills/another-skill"]
```

`steps` controls execution order and enablement. Listed steps run first in the
given order; unlisted steps retain their built-in relative order afterward.
A step named individually with `manul <step>` or `--only` still overrides
config disablement; steps selected through the `brew` alias do not. Without a `steps` setting, the recommended order and enablement
from `config.example.toml` are used.

See `config.example.toml` for every supported key. The legacy
`[brew].packages` key remains readable and is migrated to typed `brews` and
`casks` lists (using Homebrew metadata, not just current install state) when
a brew subcommand next saves the file. Entries Homebrew can't resolve are
kept under `[brew].unresolved_packages` instead of being guessed into the
wrong list.

These root-level keys change where content comes from or what `manul init`
installs:

| Key | Default | Description |
|---|---|---|
| `source_repo` | `"jablonkai/agent-tools"` | GitHub `OWNER/REPO` the `agents` and `claude-md` steps sync from. |
| `agents_path` | `"agents"` | Directory inside `source_repo` holding `<name>.agent.md` subagent files. |
| `claude_md_path` | `"instructions/CLAUDE.md"` | File inside `source_repo` synced to `~/.claude/CLAUDE.md`. |
| `flutter_dir` | `"~/Utils/flutter"` | Where `manul init` extracts the Flutter SDK and whose `bin` is added to `PATH`; must be absolute or start with `~/`. |
| `rtk_agents` | Claude Code, Cursor, OpenCode, Codex, Copilot | `manul init` runs `rtk init` for each `"LABEL\|CMD\|RTK_INIT_ARGS"` entry whose `CMD` is on `PATH`; skipped when `rtk` is not installed. |

```toml
source_repo = "me/agent-tools"
agents_path = "agents"
claude_md_path = "instructions/CLAUDE.md"
flutter_dir = "~/Utils/flutter"
rtk_agents = ["Claude Code|claude|--global --auto-patch"]
```

Two `[brew]` settings shape the opt-in `brew-casks` step:
`cask_upgrade = "configured"` upgrades only outdated casks listed in
`[brew].casks` instead of every installed cask (`"all"`, the default), and
`cask_greedy = true` passes `--greedy` so casks that update themselves are
upgraded too (also for `manul brew update cask PACKAGE`), and to
`brew outdated` so they are listed. These keys need
manul 0.3.87 or newer.

Homebrew packages can be managed directly:

```bash
manul brew install jq
manul brew install visual-studio-code
manul brew uninstall jq
manul brew install mas 497799835
manul brew install --mas 497799835
manul brew install cask visual-studio-code
manul brew install --cask visual-studio-code
manul brew update vscode editorconfig.editorconfig
manul brew uninstall whalebrew whalebrew/wget
manul brew install tap tw93/tap
manul brew uninstall --tap tw93/tap
```

Configuration changes are written only after the package-manager operation
succeeds. The `[brew]` table is edited in place: comments and other settings
are kept, and only the changed list is written. Each list replaces its
built-in default, so the first change to a list that has defaults (`taps`,
`brews`) records the defaults plus your change. Config entries are matched by name: a short formula or cask name
matches its tap-qualified entry (`mole` matches `tw93/tap/mole`), and taps and
VS Code extension ids match case-insensitively. A VS Code entry may pin a
version (`publisher.name@1.2.3`); it is installed whenever another version is
present.
Every explicit package type accepts both `TYPE` and `--TYPE` (for example,
`cask`/`--cask`, `tap`/`--tap`, `mas`/`--mas`, `vscode`/`--vscode`, and
`whalebrew`/`--whalebrew`). The type is optional for formulae and casks, and
required for taps, Mac App Store apps, VS Code extensions, and Whalebrew
images. Taps support only `install` (`brew tap`) and `uninstall`
(`brew untap`) and must be `USER/REPO`. Mac App Store entries must be the
numeric App Store id shown by `mas list`; app names are rejected. VS Code
entries must be `publisher.name[@version]`, and no entry may be a URL or a
local path.

`manul brew drift` reports what is installed but missing from `[brew]`, so
the config can catch up with packages installed by hand. It lists formulae
installed on request that nothing else depends on (`brew leaves
--installed-on-request`, so dependencies are not reported), casks, Mac App
Store apps, VS Code extensions, taps and Whalebrew images, each with the `manul brew install …`
command that adopts it. Short and tap-qualified names, letter case and
Homebrew aliases (`python3` for `python@3.13`) all count as configured, as do
the packages `manul init` installs (`init_brew_formulas`, `init_brew_casks`). It
never changes anything; a kind whose tool (`mas`, `code`, `whalebrew`) is
missing is skipped. Homebrew's own taps and the taps of tap-qualified entries
(`tw93/tap` for `tw93/tap/mole`) are not reported.

```bash
manul brew drift
```

## Steps

Use `manul --list` for the authoritative ordered list. Homebrew maintenance is
split into independent steps:

| Step | Default | Behavior |
|---|---|---|
| `brew-install` | yes | Installs all missing configured package types. |
| `brew-update` | yes | Runs `brew update --verbose` and lists outdated packages (pinned ones marked) from one `brew outdated --json=v2` query that the upgrade steps reuse; with nothing outdated they run no `brew upgrade`. |
| `brew-upgrade` | yes | Upgrades formulae and suppresses implicit cleanup; the summary lists pinned formulae separately. |
| `brew-casks` | opt-in | Upgrades casks without quitting apps: every installed cask, or only configured ones with `[brew].cask_upgrade = "configured"`; self-updating casks only with `[brew].cask_greedy = true`. |
| `brew-mas` | yes | Updates configured Mac App Store apps with `mas`. |
| `brew-vscode` | yes | Updates installed configured VS Code extensions in one `code` invocation. |
| `brew-whalebrew` | yes | Pulls newer images for configured Whalebrew packages; skipped when the Docker daemon is not running. |
| `brew-autoremove` | opt-in | Runs `brew autoremove` to remove dependencies no installed formula needs; runs before `brew-cleanup`. |
| `brew-cleanup` | opt-in | Runs `brew cleanup --prune=all`. |
| `brew-doctor` | opt-in | Runs diagnostics separately. |

The `brew` step alias expands to every `brew-*` step. `--skip brew` skips all
of them. `--only brew` selects all of them but still honors `enabled = false`
in the config, so opt-in steps such as `brew-casks`, `brew-autoremove`,
`brew-cleanup` and `brew-doctor` stay off unless enabled or named individually
(`--only brew,brew-cleanup`).

[Mole](https://mole.fit) (`mo`, installed from `tw93/tap/mole`) is split into
independent steps, mirroring the CleanMyMac CLI and Homebrew splits. Each step
runs a single bare `mo` subcommand with no extra flags, and is recorded as
skipped when `mo` is not on `PATH`:

| Step | Default | Runs | Behavior |
|---|---|---|---|
| `mo-clean` | yes | `mo clean` | Frees disk space by deleting caches, logs, temporary files and leftovers of already-uninstalled apps. Paths protected with `mo clean --whitelist` are kept. |
| `mo-optimize` | yes | `mo optimize` | Refreshes system caches and services and repairs safe maintenance issues. Items protected with `mo optimize --whitelist` are left alone. |
| `mo-purge` | opt-in | `mo purge` | Removes project build artifacts from configured scan paths. |
| `mo-installer` | opt-in | `mo installer` | Finds and removes downloaded installer files. |

`mo-clean` is destructive, aimed at regenerable data; `mo-optimize` mainly
changes system state (caches, services). Mole may prompt interactively; Manul does not pass `--dry-run` or any
force flag, and `manul --dry-run` only prints the commands. Preview the effect
with `mo clean --dry-run` or `mo optimize --dry-run`. Clean runs before optimize.
To skip either step once, use `manul --skip mo-clean,mo-optimize`; to disable it
permanently, set `enabled = false` for its entry in the `steps` list of the user config.

Configure project scan directories with `mo purge --paths` and preview either
operation with `mo purge --dry-run` or `mo installer --dry-run` before enabling
the corresponding Manul step.

CleanMyMac CLI cleanup and optimization are also available as independent
steps. Install the CLI with `brew install --cask macpaw/taps/cleanmymac-cli`.

| Step | Default | Behavior |
|---|---|---|
| `cleanmymac-clean` | yes | Scans and reviews system and developer junk. |
| `cleanmymac-optimize` | yes | Runs all CleanMyMac CLI maintenance tasks. |
| `cleanmymac-purge` | opt-in | Scans and reviews project build artifacts. |

Both cleanup commands retain CleanMyMac CLI's interactive review and
confirmation; Manul does not pass `--force`.

The `macos` step is check-only: it runs `softwareupdate -l` (when available)
and prints a concise summary such as `macOS: 2 update(s) pending (1 require
restart)` followed by the pending update labels and titles, or `macOS: no
updates pending`. Manul never installs OS updates itself, because they may
restart the machine; install them manually with `softwareupdate -i -a`. A
failing `softwareupdate` is recorded as a failed step.

The opt-in `cleanup` step runs package-manager cache commands (`npm`, `pnpm`,
`yarn`, `poetry`, `gem`, `dotnet`, `pip`) from `$HOME`, so project-level
config in the directory manul was started from cannot redirect them, and removes only a curated list of
developer cache directories beneath `$HOME` (for example
`~/Library/Caches/deno`, `~/Library/Caches/ms-playwright`,
`~/Library/Caches/go-build`, `~/.gradle/caches`, Xcode `DerivedData` and
Android Studio caches). It never wipes all of `~/Library/Caches`, nor
`~/.m2/repository` or `~/.cocoapods/repos`, which can hold locally installed
Maven artifacts and private CocoaPods spec repos, and every
target is re-verified to lie strictly inside `$HOME`. Preview it with
`manul --dry-run cleanup`. `docker system prune -f` removes stopped
containers, unused networks, dangling images and build cache, so it runs only
when explicitly enabled:

```toml
[cleanup]
docker = false  # default; true adds `docker system prune -f`
```

The `android` step (on by default) runs `android update` to refresh the
Android CLI and then `android sdk update`, which updates every installed SDK
package; it is skipped once when the `android` CLI is not on `PATH`.
`android_sdk_packages` is only the list `manul init` installs (with
`android init` and `android sdk install <packages>`); it does not scope the
recurring update. The separate `android-skills` step installs and updates the
global `android:` skill entries (from enabled groups and `extra_skills`).

The `flutter` step runs `flutter upgrade --force`, which discards local Flutter
SDK framework or engine changes. To preserve them and run plain
`flutter upgrade` instead, opt out explicitly:

```toml
flutter_upgrade_mode = "safe"  # "force" (default) or "safe"
```

Any other value is rejected as a configuration error.

To switch the Flutter SDK to a specific channel before upgrading, set
`flutter_channel`. Manul then runs `flutter channel <value>` followed by the
upgrade; if channel selection fails, the step is recorded as failed and the
upgrade is skipped. The empty default leaves the current channel unchanged.

```toml
flutter_channel = "stable"  # e.g. "stable", "beta", "main"; "" = unchanged
```

Values must match `[A-Za-z0-9._-]` and must not start with `-`; anything else
is rejected as a configuration error. Exact SDK version pinning is out of scope
for the recurring update step.

### Custom agents and global CLAUDE.md

The `agents` step syncs each configured agent into `~/.claude/agents/<name>.md`
and the `claude-md` step syncs `~/.claude/CLAUDE.md`, both from the configured
source repository. The sync step is additive: files are added or updated, never
deleted (see `manul agents prune` below).

- Remote content is fetched in full first; if the fetch fails, the local file is
  left untouched.
- A local file identical to the fetched content is reported as unchanged and
  not rewritten.
- A local file that differs from what manul last synced there (for example,
  one you edited) is first copied to `<file>.bak`, replacing any earlier
  backup, and the step reports where the backup went. Restore local edits from
  that file if needed. A file still holding manul's last synced content is
  updated without a backup, so a later upstream change never overwrites the
  backup of your edit. Hashes of synced content are kept in
  `~/.config/manul/synced/`. If that record is missing (never synced, deleted,
  or unwritable), an existing `<file>.bak` is kept and the backup goes to the
  first free `<file>.bak.N` instead; a failed record write is shown as a
  warning.
- The new content is written to a temporary file in the same directory and
  renamed into place, so an interrupted run never leaves a partial file.
  Symlinked destinations are followed and existing permissions are kept.
- `--dry-run` fetches the content and reports whether each file would be
  created, updated (with its backup path), or is unchanged, without writing.
- An agent manul synced earlier but that is no longer in `agents` is reported
  in the summary and left in place. Agent files manul never synced are
  ignored.

To remove those orphaned agents, run the opt-in prune:

```bash
manul agents prune --dry-run  # list what would be removed
manul agents prune
```

It deletes only agent files manul created that still hold exactly what the
last sync wrote. Files edited since then, and symlinked agent files, are left
in place and reported.

### Cargo-installed tools

Rust maintenance is split by ownership:

| Owner | Covers | Managed by |
|---|---|---|
| `rust` step (default) | Every installed Rust toolchain and its components | `rustup update` |
| rustup components (e.g. `clippy`, `rustfmt`) | Toolchain components | rustup itself; never listed in `[cargo]` |
| `cargo-tools` step (opt-in) | Explicit `[cargo].tools` crates | `cargo install` + cargo-update |
| `cargo-tools` with `update_all = true` | Every other `cargo install`ed binary | `cargo install-update --all` |

The `rust` step deliberately does not scope toolchains or components:
`rustup update` already refreshes everything rustup installed. It never
touches `cargo install`ed binaries; those belong to `cargo-tools`, and manul
never installs cargo-update on its own during an update run.

```toml
steps = [{ id = "cargo-tools", enabled = true }]

[cargo]
tools = ["cargo-edit", "cargo-nextest"]
update_all = false
```

The `cargo-tools` step is opt-in because updates can trigger long native
builds; `manul cargo-tools` runs it explicitly. It is skipped when Cargo is
unavailable. It reads `cargo install --list`, runs `cargo install <crate>` for
missing tools, and `cargo install-update <crate>` for each installed one, so
every tool is reported separately. A tool pinned as `name@MAJOR.MINOR.PATCH`
(e.g. `ripgrep@14.1.0`, optional pre-release) is installed with
`cargo install <crate> --version <pin>`, skipped while `cargo install --list`
reports that exact version, and reinstalled with `--force` when the pin
changes; pinned tools are never passed to `cargo install-update <crate>`.
`update_all = true` can still move them off their pin (manul warns), and the
next run reinstalls the pinned version. Other Cargo-installed binaries are left
alone unless `update_all = true`, which additionally runs
`cargo install-update --all`. `manul init` installs
[cargo-update](https://github.com/nabijaczleweli/cargo-update) when Cargo
tools are configured; without it, updates are skipped. Crate names must start
with an ASCII letter or digit and contain only `[A-Za-z0-9_-]`; names that differ
only in case or in `-` versus `_` count as the same crate, so listing both is
rejected, as are unknown `[cargo]` keys. `--dry-run` only queries the installed
list.

### Global npm tools

The `npm-tools` step (on by default) installs and updates only the global npm
packages listed in `[npm].tools`; the embedded defaults are the CLIs that
`manul init` used to hard-code:

```toml
[npm]
tools = [
  "ctx7@latest",
  "@playwright/cli@latest",
]
```

Setting `tools` replaces the defaults (`tools = []` disables the step). It is
skipped when npm is unavailable. The step reads `npm root --global` to detect
which packages are installed, then runs `npm install --global <spec>` for each
configured package separately, so scoped names and version specs or dist-tags
are resolved exactly as written. There is no blanket `npm update --global`;
other global packages are left alone. `manul init` installs missing configured
packages, and reinstalls an installed one only when its spec pins an exact
version (e.g. `ctx7@1.2.0`) that differs from the installed `package.json`
version.

To avoid mixing npm-owned binaries with Homebrew (or other) installations, a
package that is not installed with npm is skipped with a warning when its
executable already resolves outside npm's global `node_modules` (e.g. into the
Homebrew Cellar); an installed package whose executable is shadowed by another
manager is still updated, with a warning. Each entry must be `name` or
`@scope/name`, optionally followed by `@<version|range|tag>`: names use
`[A-Za-z0-9._~-]` and start with a letter or digit, versions use
`[A-Za-z0-9.+_~^<>=*-]`. Leading `-`, whitespace, control characters, URLs,
paths, git specs, duplicates and unknown `[npm]` keys are rejected.
`--dry-run` only queries the global root.

### uv-managed Python tools

The `uv-tools` step (on by default, but a no-op until tools are configured)
manages only the Python CLIs listed in `[uv].tools`:

```toml
[uv]
tools = [
  "ruff",
  "pre-commit",
  "mkdocs[i18n]>=1.6,<2",
]
```

It is skipped when uv is unavailable or no tools are configured. The step
reads `uv tool list --show-version-specifiers --show-extras` to detect
installed tools (names are compared after PEP 503 normalization), runs
`uv tool install <spec>` for each missing tool and `uv tool upgrade <name>` for
each installed one, so every tool is reported separately. `uv tool upgrade`
keeps the version constraints and extras recorded when the tool was installed;
when the configured spec no longer matches them, the tool is reinstalled with
`uv tool install --force <spec>` instead. That happens when a constraint was
added or removed, when the extras differ, or when a plain numeric constraint
(such as `==0.6.0` or `>=1.6,<2`) differs from the recorded one; changed
constraints with pre/post/local releases keep the upgrade behavior. A uv too
old to report specifiers or extras skips that comparison. `uv tool upgrade --all` is never run, so other uv tools are
left alone.

uv and pipx keep separate ownership: the `pipx` step upgrades pipx packages,
and a configured tool that is not installed with uv is skipped with a warning
when its executable already resolves into a pipx virtual environment. Specs
must be `name`, optionally `name[extra,...]`, optionally followed by
comma-separated constraints (`==`, `!=`, `<=`, `>=`, `<`, `>`, `~=`, `===`),
with names and extras in `[A-Za-z0-9._-]` starting and ending with a letter
or digit. Leading `-`, whitespace, control characters, URLs, paths,
environment markers, duplicates (after normalization) and unknown `[uv]` keys
are rejected. `--dry-run` only queries `uv tool list`.

The `pipx` step runs `pipx upgrade-all`. It first reads `pipx list --short`;
when a venv reports an invalid (missing) Python interpreter, typically after
a Homebrew Python upgrade, it runs `pipx reinstall-all` before upgrading.
Failures are reported per command, not per package. `--dry-run` only queries
`pipx list --short` and prints the commands it would run.

## GitHub CLI extensions

The `gh-ext` step first reads `gh extension list`. When no extensions are
installed it reports `no gh extensions installed` and skips the upgrade;
otherwise it runs `gh extension upgrade --all` once (a failure is recorded as a
single step failure) and then prints each checked extension with its
repository and version. `--dry-run` prints both commands without running them.

## SDKMAN candidates

The `sdk` step (on by default, skipped when `~/.sdkman` is not installed) runs
`sdk selfupdate` and `sdk update`, then manages only the candidates listed in
`[sdkman].candidates` (default `["kotlintoolchain"]`):

```toml
[sdkman]
candidates = ["kotlintoolchain", "java", "gradle"]
```

Each candidate is its own command: `sdk install <candidate>` when it is not
installed yet, otherwise `sdk upgrade <candidate>`, so one failing candidate
does not stop the others. A blanket `sdk upgrade` of every installed candidate
is never run; `candidates = []` updates only SDKMAN itself. The
`kotlin --version` warm-up runs only when `kotlin` or `kotlintoolchain` is
listed. SDKMAN re-reads `~/.sdkman/etc/config` on every `sdk` call, so an
environment `sdkman_auto_answer` cannot override it; manul therefore answers
SDKMAN prompts by piping `yes` and never edits that file. Candidate names must
use `[a-z0-9_-]` and start with a letter or digit; duplicates and unknown
`[sdkman]` keys are rejected.

## Project skills

Projects declare their skill requirements in a safe, literal-only
`.manul.conf`. manul never sources or executes it, and refuses a file larger
than 64 KiB (or not valid UTF-8) with an error for that project:

Skills install via `gh skill install` (missing skills) and `gh skill update`
(installed skills, once per target with `--dir <its skills directory>`, so no
other agent directory or repository is touched; a symlinked skill directory is
not updated, as gh does not follow it); an optional `@VERSION` suffix pins a skill to a git tag or
commit SHA. A pinned skill is never updated. manul records each installed
skill's source (`repo|path`, plus `@ref` when pinned) in
`<skill>/.manul-version` and reinstalls the skill when its repository, path or
pin changes. Without that record (gh drops it when it updates a skill), and
always in a project, the repository and path gh noted in the skill's
`SKILL.md` must match the configured ones; otherwise the skill is reinstalled
from the configured source, overwriting its files. A `SKILL.md` that is a
symlink is never written through: globally it is left in place. In a project, a
skill directory containing any symlink is refused and recorded as a failure,
because gh would write the skill's files through it.
Android skills are global-only — `android:` entries inside a
project config are ignored with a warning. An unknown skill group (globally in
`enabled_groups` or in a project's `SKILL_GROUPS`) prints a warning and is
recorded as a failure for that group only; skills from every known group and
extra skill still install. Skills install into a directory named after the
last path segment, so entries are deduplicated by that name: repeating the
same entry installs it once, while the same name with a different repository,
path or pin is recorded as a failure naming both entries, and only the first
is installed. In `config.toml`, an invalid (not a single word) `skill_targets` value, a malformed
`extra_skills` or skill-group entry, or an invalid `enabled_groups` name is a
configuration error; in a project's `.manul.conf`, an unsupported `TARGETS`
value or malformed skill entry is skipped and recorded as a failure while the
valid ones still install. The pin marker is always written as a fresh file,
never through a symlink, and a failure to write it is recorded as a failure; a
symlinked or oversized marker counts as no recorded pin. A project skill
directory (or skill) that resolves outside the project root or into its
`.git`, for example through a symlink, is refused and recorded as a failure for that target. An unreadable
project registry fails the `projects` step, and an unresolvable `$HOME` fails
the `skills`, `android-skills`, `agents` and `claude-md` steps.

After each global install or update, manul records the skill directory and a
hash of its contents in `~/.config/manul/synced-skills/`. A recorded skill
that is no longer configured (dropped from its group, `extra_skills` or
`skill_targets`) is reported in the `skills` summary and left in place. Skills
manul never installed or updated, and project skills, are ignored. To remove
the orphans, run the opt-in prune:

```bash
manul skills prune --dry-run  # list what would be removed
manul skills prune
```

It deletes only recorded skill directories beneath `$HOME` that are unmodified
since manul last installed or updated them; edited directories are left in
place and reported, and symlinks are never touched. With an unknown skill
group or conflicting entries in the config it removes nothing.

Skill entries are `owner/repo|path[@pin]` (a leading `gh:` is accepted but not
needed) or `android:path` (the skill's directory in the android/skills
repository, e.g. `android:jetpack-compose/adaptive`). A path is passed to gh as
`<path>/SKILL.md`, so it installs exactly that directory even from repositories
that do not use the `skills/*/SKILL.md` layout. Skill targets (`skill_targets`, `TARGETS`) are
passed verbatim to `gh skill install --agent <target> --scope user` (or
`--scope project`), so any agent gh supports works; there are no aliases. The
defaults are `claude-code`, `antigravity2.0` (`~/.gemini/config/skills`, read
by the Antigravity 2.0 app, the IDE and the `agy` CLI) and `universal`
(`~/.agents/skills`). manul knows where gh installs the common agents
(`claude-code`, `antigravity`, `antigravity-cli`, `antigravity2.0`,
`opencode`, `universal`, `codex`, `gemini-cli`, `github-copilot`, `cursor`,
`kiro-cli`, `kilo`) and uses that for the already-installed and pin checks,
the project symlink guard and orphan tracking. Any other global target is
reinstalled by gh on every run without that bookkeeping; in a project it is
refused, because the symlink guard cannot be applied.

```bash
SKILL_GROUPS=(flutter firebase)
EXTRA_SKILLS=("owner/repo|skills/my-skill")
TARGETS=(claude-code universal)
```

`TARGETS` defaults to `claude-code` and `universal`; `TARGETS=(...)` replaces
that list, while `TARGETS+=(...)` adds to it.

The Rust parser never executes this file and rejects substitutions, commands,
expansions, escapes, and unknown assignments. Each assignment, including its
whole `( … )` array, must fit on one line; multi-line arrays are rejected.
Quoted and unquoted text must be separated by whitespace: `"a"b` or `a"b"` is
an error rather than one joined word as in Bash, so write a pinned skill as
`"owner/repo|skills/my-skill@v1.2.0"`. A leading UTF-8 BOM is ignored.

```bash
manul project init [PATH]
manul project add [PATH]
manul project list
manul project refresh [--dry-run] [PATH]
manul project remove [PATH]
manul project prune [--dry-run]
manul project hooks [--dry-run] [--all | PATH]
```

The project registry is the trust boundary: only registered projects get
their `.manul.conf` skills installed and take part in project steps such as
`mise-projects`, `project hooks --all` and the project `.xcode-version`.
Registering a project therefore always needs your consent. When a normal run
starts inside an unregistered project, the root-level `auto_register` setting
decides what happens:

```toml
auto_register = "ask"  # default; or "always" / "never"
```

- `ask` (default): on a terminal, manul shows the project root and the skill
  groups, extra skills and agent targets its `.manul.conf` names, then asks
  before registering. Without a terminal (CI, pipes) it never registers and
  prints a hint to run `manul project add` instead.
- `always`: registers the project without asking.
- `never`: never registers automatically; use `manul project add`.

`--dry-run` never prompts or registers; it only reports what would happen.

Project discovery only searches inside `$HOME`: a `.manul.conf` above your
home directory, or reached from a working directory outside it (for example in
a shared `/tmp`), is never picked up. A symlinked `.manul.conf` is ignored by
discovery and refused by `manul project add`.

### Pre-commit hooks

`manul project hooks` runs `pre-commit install --install-hooks` inside a
registered project that contains `.pre-commit-config.yaml`. Like the other
`project` subcommands it defaults to the current directory (or the registered
`.manul.conf` root above it); `--all` processes every registered project and
reports each one separately. Unregistered paths are rejected; registered
projects without `.pre-commit-config.yaml`, or whose directory is missing, are
skipped with a reason. `--dry-run` only prints the commands.

This is **trust-sensitive**: pre-commit downloads, installs, and later runs the
hook code the repository declares, so only use it for repositories you trust.
It is an explicit command and never part of the normal update run. Manul does
not pass `--overwrite` (pre-commit keeps its existing-hook migration), never
installs global hooks, and never changes `init.templateDir` or `core.hooksPath`.
`pre-commit autoupdate` is intentionally not run, because it rewrites
`.pre-commit-config.yaml`.

Manul does not install pre-commit itself; when it is missing, the command fails
with a hint. Manage it with uv by adding `"pre-commit"` to `[uv].tools` and
running `manul --only uv-tools`.

### Project toolchains (mise)

The opt-in `mise-projects` step installs the tool versions that registered
projects pin with [mise](https://mise.jdx.dev/). Enable it in `steps`, or run
it once with `manul mise-projects`:

```toml
steps = [{ id = "mise-projects", enabled = true }]
```

- It iterates only registered projects (`manul project add`); the registry is
  the trust boundary, and there is no extra `.manul.conf` opt-in key.
- A project is eligible when its root contains `mise.toml`, `.mise.toml` or
  `.tool-versions`. Other projects, and registered directories that no longer
  exist, are skipped with a reason.
- Manul runs exactly `mise install` with the project as the working directory,
  with no project-derived arguments. It never runs `mise upgrade` or `mise use`
  and never edits version declarations. A `mise.lock` is honored by mise when
  present but is not required.
- Each project is reported separately; one failure does not stop the others.
  `--dry-run` only prints each project's command.
- Worktrees are not required to be clean. For Git projects, manul compares
  `git status --porcelain` for tracked files before and after `mise install`
  and prints a warning listing any unexpected tracked changes; it does not
  revert them.
- The step is skipped as "not installed" when `mise` is not on `PATH`.
  `manul init` installs mise with Homebrew only when this step is enabled.
- mise refuses untrusted `mise.toml`/`.mise.toml` files; run `mise trust` once
  in the project yourself. Manul does not trust configs on your behalf.

**Ownership boundary.** mise does not replace any existing step: `rust`,
`sdk`, `flutter`, `npm-tools`, `uv-tools`, `pipx` and the others keep owning
the global toolchains and tools they manage. mise only installs the versions a
project pins. Avoid declaring the same tool (for example Java, Rust, Node,
Python or Flutter) both in a project's mise config and through a global step
unless you intend the project-pinned version to shadow the global one inside
that project; manul does not detect or reconcile such overlaps.

**PATH and activation.** Manul does not edit shell configuration. To use the
installed versions, set up mise yourself, either with `mise activate` in your
shell rc (for example `eval "$(mise activate zsh)"` in `~/.zshrc`) or by adding
mise's shims directory to `PATH`. See the
[mise getting-started guide](https://mise.jdx.dev/getting-started.html).

### Xcode versions (xcodes)

The opt-in `xcode` step manages one exact Xcode version with
[xcodes](https://github.com/XcodesOrg/xcodes). It is disabled in the default
update sequence (large downloads and selection changes); run it explicitly with
`manul xcode` (or `--only xcode`), and `manul init` runs it too. It is only
active when `[xcode].version` is set, and only on macOS.

```toml
[xcode]
version = "26.0"            # exact stable version, e.g. "26.0" or "16.4.1"
select = true               # default false; runs `xcodes select` (sudo prompt)
runtimes = ["iOS 26.0"]     # "<Platform> <version>"; iOS, watchOS, tvOS, visionOS
```

The step installs xcodes with `brew install xcodes` if it is missing, reads the
local `xcodes installed` list, runs `xcodes install <version>` unless that
stable version is already installed, runs `xcodes select <version>` when
`select = true` and it is not already selected, and runs
`xcodes runtimes install "<runtime>"` for each listed runtime that
`xcodes runtimes` does not report as installed or bundled. `--latest` and beta
flags are never passed. Versions must be `MAJOR.MINOR[.PATCH]` digits only, so
beta, RC and prerelease strings (`26.0 Beta 3`, `26.1-rc`), whitespace, and
leading `-` are configuration errors; runtimes must be exactly one allowed
platform, one space, and such a version. Duplicate runtimes and unknown
`[xcode]` keys are rejected.

When manul runs inside a registered project (a directory tree under `$HOME`
with `.manul.conf`, listed by `manul project list`) whose root contains
`.xcode-version`, that version overrides `[xcode].version`; an unregistered
project's `.xcode-version` is ignored. The file is read as untrusted data,
never sourced or executed: it must be a regular file (not a symbolic link) of
at most 64 bytes with exactly one line that passes the same version validation, otherwise the step fails without
running xcodes. `select` and `runtimes` always come from the user config.

Apple ID credentials are never stored in manul configuration; xcodes prompts
for them (or uses its own keychain entry), and `sudo` prompts come from xcodes
itself. A failed `xcodes` action is recorded as a step failure with xcodes'
exit status (check authentication, free disk space, sudo access and
macOS/Xcode compatibility in its output), and dependent actions (select after a
failed install, runtimes after a failed install/select) are skipped.
`--dry-run` prints the commands without downloading or authenticating; it
still runs the local, read-only `xcodes installed` query, but not the
network-backed `xcodes runtimes` listing.

### Dotfiles (chezmoi)

manul can bootstrap and update dotfiles managed with
[chezmoi](https://www.chezmoi.io/). chezmoi owns shell, Git, editor, terminal
and similar dotfiles; manul keeps owning packages, SDKs, agent skills and
project synchronization.

```toml
[chezmoi]
repo = "git@github.com:user/dotfiles.git"
apply_on_init = true   # default true
run_scripts = false    # default false
```

`repo` accepts `https://host/path`, `ssh://[user@]host[:port]/path`,
`user@host:path`, or chezmoi's GitHub shorthand `owner` / `owner/repo`.
Leading `-`, whitespace, control characters, other schemes (`file://`,
`http://`) and git `transport::address` forms are rejected, and unknown
`[chezmoi]` keys are configuration errors; arbitrary chezmoi arguments cannot
be configured.

When a repository is configured, `manul init` (right after Homebrew) installs
chezmoi with `brew install chezmoi` if it is missing and, only when no chezmoi
source directory exists yet (`chezmoi source-path`, by default
`~/.local/share/chezmoi`), runs
`chezmoi init --apply --exclude=scripts -- <repo>`. An existing source
directory is never replaced or reinitialized, so `init` stays idempotent. With
`apply_on_init = false` only `chezmoi init -- <repo>` runs. After a successful
apply manul reloads its configuration, so a chezmoi-managed
`~/.config/manul/config.toml` drives the rest of `init` and the following
steps; if the reloaded file is invalid the failure is recorded and the
previous configuration stays in effect.

On a fresh machine, where the manul config itself comes from the dotfiles
repository, pass the repository on the command line (validated exactly like
`[chezmoi].repo`; it overrides the configured value):

```bash
manul init --chezmoi-repo git@github.com:user/dotfiles.git
```

The opt-in `chezmoi` step (disabled by default; run `manul chezmoi` or
`--only chezmoi`) runs `chezmoi update --exclude=scripts` — git pull and apply
— and skips with a reason when chezmoi is not installed or not initialized.
`--force` is never passed, so chezmoi keeps its normal conflict handling and
prompts. `--dry-run` prints the `brew`/`chezmoi init`/`chezmoi update` commands
without cloning, applying or installing (it still runs the read-only
`chezmoi source-path`).

Ownership and security:

- Keep Homebrew and other packages in manul (`[brew]`, `[npm]`, ...) rather
  than in chezmoi `run_onchange_` package scripts.
- Do not let chezmoi manage paths manul generates, such as agent and skill
  directories.
- chezmoi scripts are excluded unless `run_scripts = true`. Enabling them is
  an explicit trust decision: scripts from the configured repository execute
  local commands.

## Bootstrap and security

`manul init` installs missing tools idempotently, then continues with the normal
step run. `--skip` also applies to the bootstrap: `manul init --skip xcode,chezmoi`
neither applies dotfiles nor installs/selects Xcode. The skippable sub-actions
are `chezmoi`, `rust`, `cargo-tools`, `android`, `mise-projects`,
`brew-install`, `npm-tools`, `pipx`, `flutter`, `sdk` and `xcode`; `--only`
does not narrow the bootstrap. Remote Homebrew, Android, gen-ai, SDKMAN, and rustup installers are downloaded to a
temporary file, optionally checked against `pin_sha256`, syntax-checked, and
only then executed. Flutter is always verified against the SHA-256 in the
official release manifest, with an optional additional user pin.

By default `manul init` installs the manifest's latest stable Flutter SDK. To
install an exact version instead, set `flutter_version`; it is resolved from
the official release manifest for the current platform and CPU architecture,
and `init` fails before downloading anything if that version is not listed or
has no compatible archive. Manifest checksum verification and the optional
`flutter|<sha256>` pin still apply to the selected archive. The recurring
`flutter` update step ignores this setting.

```toml
flutter_version = "3.24.3"  # "" (default) = latest stable
```

Values must match `[A-Za-z0-9._+-]` (at most 64 characters) and must not start
with `-`; anything else is rejected as a configuration error.

```toml
pin_sha256 = [
  "android|<sha256>",
  "gen-ai|<sha256>",
  "homebrew|<sha256>",
  "sdkman|<sha256>",
  "rustup|<sha256>",
  "flutter|<sha256>",
]
```

Each label may appear only once; a duplicate is rejected as a configuration
error.

`manul pins` downloads every pinnable installer (without running it) and
prints a ready-to-paste `pin_sha256` array with their current SHA-256
checksums. Entries not pinned yet are marked `# not pinned yet`, and entries
whose checksum differs from the configured pin are marked `# CHANGED`. The
`flutter` entry is the manifest checksum of the archive `init` would install
for `flutter_version` on this platform. A failed download is reported as a
comment line and makes the command exit non-zero. Review a changed installer
before pinning it.

Homebrew uses its upstream-recommended installer. The `self` step first reads
the latest stable GitHub Release of `manul_repo` (drafts and prereleases are
excluded; only `vMAJOR.MINOR.PATCH` tags are accepted) and compares it
numerically with the installed version. When the release is not newer it
reports manul as up to date without building anything. When the release
publishes a prebuilt binary for this platform (`manul-aarch64-apple-darwin`,
`manul-x86_64-apple-darwin` or `manul-x86_64-unknown-linux-gnu`) together with its `.sha256` file, the step
downloads both — with `gh release download` when the metadata came from `gh`,
otherwise from the asset API with curl and the same token handling as the
lookup — and installs the binary only if its SHA-256 matches; no Rust
toolchain is needed, and a mismatch fails the step. Because the checksum file
lives in the same release, the binary is also checked against its GitHub
build-provenance attestation (`gh attestation verify <asset> --repo
<manul_repo> --signer-workflow <manul_repo>/.github/workflows/release.yml`),
which someone able to rewrite release assets cannot forge; an attestation
signed by any other workflow of the repository is rejected. A
failed attestation check fails the step without installing anything. It is
reported as not verified, and the binary is installed on its SHA-256 alone,
only when `gh` is not installed or has no valid login (the metadata was read
with curl, and a warning is printed before the download) or
when `manul_repo` is private, where `release.yml` cannot publish attestations.
Without such an asset it
falls back to building with Cargo (skipped when cargo is not installed): a
local `rustc` older than manul's minimum supported Rust fails the step with a
`rustup update` hint before building; otherwise it builds that release tag with
Cargo into a temporary root. Either way it replaces only an installed
`manul_install_path` (which must be absolute or start with `~/`; a relative
value is a config error). Activation is transactional: the new binary is staged as a
temporary file in the install directory and verified (non-empty, executable,
and `--version` must report exactly the release version); the current binary
is then copied to `<manul_install_path>.bak` (a single rollback copy, replaced
on each successful update) and the staged binary is activated with an atomic
rename. A symlinked `manul_install_path` is followed: the file it points to
is updated (and backed up as `<target>.bak` beside it) and the link is kept;
the running binary counts as installed when both paths resolve to the same
file. Temporary files are removed on every path. The release is looked up
with `gh api` when `gh` is installed and authenticated, so a private
`manul_repo` works; when `gh` is missing, not logged in or its login is
rejected (HTTP 401), the GitHub API is queried with curl instead, sending
`GH_TOKEN` or `GITHUB_TOKEN` (when set) as an `Authorization` header through
curl's stdin config, never on the command line. A 404 (private repository
without access, or no published release) skips the step with a hint about
`gh auth login` / the token. Any other `gh` failure (rate limit, outage,
network) fails the step rather than falling back to a download whose build
provenance cannot be verified. Malformed release metadata, other API errors,
download, checksum, build or verification failures, and staging, backup, or activation errors fail
the step and leave the installed binary untouched. To
roll back, run `manul self rollback` (`-n`/`--dry-run` only reports): it
checks that the `.bak` copy reports a manul version, atomically restores it
over `manul_install_path` (following a symlink like the update), keeps the
backup, verifies the restored binary with `--version` and prints the version
rolled back to; without a usable backup it fails and changes nothing. Running
from a checkout never overwrites the installed binary, and `--dry-run` does not
query GitHub, download, build, back up, install, or restart anything.

After a successful update the same invocation continues under the new binary:
manul starts it as a child process with the original arguments unchanged and
exits with the child's exit code. The child resumes after the `self` step — it
skips `init` and every step ordered up to and including `self`, which the
previous version already ran — so it never updates or restarts again. It also
skips project auto-registration (the parent already asked) and does not repeat
the Homebrew install, Xcode or chezmoi work the parent completed; the parent
prints a summary of its own work before restarting. The new
binary signals a successful startup (configuration loaded and arguments
validated) through a private marker file that is removed on every path. If it
exits before that marker exists, manul restores `<manul_install_path>.bak`
atomically, runs the restored previous version once (also resuming after
`self`, so there is no update/restart loop), and the invocation fails. Ordinary
step failures after a successful startup are reported normally and never roll
the update back. The private `MANUL_SELF_UPDATE_GUARD` and
`MANUL_SELF_UPDATE_MARKER` environment variables implement this handoff and
are not meant to be set by hand. manul removes both from its environment at
startup, so commands it runs (hooks, scripts, a nested `manul`) never inherit
them, and the marker is only ever created, never written over an existing
file or symlink.

## Development

The crate is split by responsibility:

| Module | Responsibility |
|---|---|
| `app/` | CLI dispatch (`mod.rs`), argument parsing (`cli.rs`), `init` bootstrap, downloads (`download.rs`), the pinned installer trust boundary (`installer.rs`) and `manul pins` (`pins.rs`) |
| `app/steps/` | ordered step registry and selection (`mod.rs`), one file per step family (brew, flutter, xcode, cargo, npm, uv, chezmoi, self-update, …) |
| `app/commands/` | `config`, `brew`, `project`, `agents prune`, `skills prune` and `self rollback` subcommands |
| `config/` | embedded defaults, strict TOML layering (`load.rs`, `sections.rs`), legacy recovery, value validation, user template |
| `projects.rs` | safe `.manul.conf` parser and project registry |
| `runner.rs` | dry-run, command execution, failure collection, summary |
| `skills.rs` | skill validation, resolution, grouping and target mapping |

Required checks:

```bash
cargo fmt -- --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo run -- --list
```

To run a single test:

```bash
cargo test --lib <name_substring>          # unit tests in src/
cargo test --test cli <module>::<name>     # end-to-end tests in tests/cli/
```

The CLI tests in `tests/cli/` run the built binary against a temporary `HOME`
and fake tools on `PATH`. `init` normally puts `/opt/homebrew/bin`,
`/usr/local/bin`, `/home/linuxbrew/.linuxbrew/bin` and `~/.linuxbrew/bin` ahead
of `PATH`; the tests set the private
`MANUL_INIT_SYSTEM_PATH` (a `PATH`-style list, empty for none) to replace those
directories, so host tools are never reached.

The Cargo package version is the single version source and releases use matching
`vX.Y.Z` tags.

### Releasing

1. Bump `version` in `Cargo.toml` (patch/minor/major per the change) and land it
   through the normal PR flow.
2. Once merged to `main`, the `Auto release` workflow
   (`.github/workflows/tag.yml`) checks whether `v<version>` from `Cargo.toml`
   already exists. If it does not, it calls the `Release` workflow, which
   creates the tag on that commit together with the GitHub Release. Only the
   current version is released; older untagged versions are not backfilled. A
   failed release leaves no tag, so the next push to `main` or a manual
   `workflow_dispatch` of `Auto release` retries it. When `CI` on `main` or
   the release failed only because GitHub had no free runner, the
   `Retry unacquired runners` workflow (`.github/workflows/retry.yml`) re-runs
   those jobs until one is found, up to 12 attempts, as long as the commit is
   still the tip of `main`. Real failures are never re-run.

   A release can still be cut by hand by pushing a tag that exactly matches the
   `version` in `Cargo.toml` (`git tag -a vX.Y.Z -m "vX.Y.Z" && git push
   origin vX.Y.Z`); a mismatch fails the release before anything is published.
3. The `Release` workflow (`.github/workflows/release.yml`) waits for the `CI`
   run on `main` for the released commit (`cargo fmt -- --check`,
   `cargo clippy --all-targets -- -D warnings`, `cargo test`,
   `cargo run -- --list` on Linux and macOS) and requires it to have succeeded
   instead of rebuilding it, then builds release binaries for
   macOS and Linux, and publishes them with `sha256` checksum files as a
   non-draft, non-prerelease GitHub Release. Any failed check or a
   tag/version mismatch stops the workflow before a release is created. An
   existing release is never replaced: `gh release create` fails if the tag
   already has one, so delete that release first to re-publish it.

## License

MIT — see `LICENSE`.
