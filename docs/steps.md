# Steps reference

Use `manul --list` for the authoritative ordered list.

## Homebrew

Homebrew maintenance is split into independent steps:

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

## Mole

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

## CleanMyMac

CleanMyMac CLI cleanup and optimization are also available as independent
steps. Install the CLI with `brew install --cask macpaw/taps/cleanmymac-cli`.

| Step | Default | Behavior |
|---|---|---|
| `cleanmymac-clean` | yes | Scans and reviews system and developer junk. |
| `cleanmymac-optimize` | yes | Runs all CleanMyMac CLI maintenance tasks. |
| `cleanmymac-purge` | opt-in | Scans and reviews project build artifacts. |

Both cleanup commands retain CleanMyMac CLI's interactive review and
confirmation; Manul does not pass `--force`.

## macOS updates

The `macos` step is check-only: it runs `softwareupdate -l` (when available)
and prints a concise summary such as `macOS: 2 update(s) pending (1 require
restart)` followed by the pending update labels and titles, or `macOS: no
updates pending`. Manul never installs OS updates itself, because they may
restart the machine; install them manually with `softwareupdate -i -a`. A
failing `softwareupdate` is recorded as a failed step.

## Cache cleanup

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

## Android

The `android` step (on by default) runs `android update` to refresh the
Android CLI and then `android sdk update`, which updates every installed SDK
package; it is skipped once when the `android` CLI is not on `PATH`.
`android_sdk_packages` is only the list `manul init` installs (with
`android init` and `android sdk install <packages>`); it does not scope the
recurring update. The separate `android-skills` step installs and updates the
global `android:` skill entries (from enabled groups and `extra_skills`).

## Flutter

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

## Custom agents and global CLAUDE.md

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

## Cargo-installed tools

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

## Global npm tools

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

## uv-managed Python tools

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

## Project toolchains (mise)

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

## Xcode versions (xcodes)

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

## Dotfiles (chezmoi)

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
