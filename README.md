# manul

`manul` is a native Rust CLI that updates developer tooling and keeps agent
skills synchronized globally and per project. One command updates Homebrew,
Rust, Flutter, Android, SDKMAN, npm and Python tools, and the skills of coding
agents such as Claude Code.

Steps run in a stable order, failures are collected instead of aborting the
remaining work, and a step whose tool is not installed is skipped. It is built
primarily for macOS; Linux binaries are published too.

## Install

Each [GitHub Release](https://github.com/jablonkai/manul/releases) publishes
prebuilt binaries for macOS (Apple silicon and Intel) and Linux (x86_64) with a
`.sha256` checksum file next to each. With the [GitHub CLI](https://cli.github.com)
logged in:

```bash
asset=manul-aarch64-apple-darwin   # Intel Mac: manul-x86_64-apple-darwin
                                   # Linux: manul-x86_64-unknown-linux-gnu
gh release download --repo jablonkai/manul --pattern "$asset*"
shasum -a 256 -c "$asset.sha256"
sudo install -m 755 "$asset" /usr/local/bin/manul
```

### From source

Building needs Rust 1.89 or newer. Install from a clone: the `manul` crate on
crates.io is an unrelated project.

```bash
git clone https://github.com/jablonkai/manul.git
cd manul
cargo install --locked --path .
```

This puts the binary in `~/.cargo/bin/manul`. The `self` step only updates the
binary at `manul_install_path` (default `/usr/local/bin/manul`) and is skipped
otherwise, so point it at the Cargo location in your
[user config](#configuration):

```toml
manul_install_path = "~/.cargo/bin/manul"
```

## Quick start

> [!IMPORTANT]
> The built-in defaults are the author's own setup. A plain `manul` run installs
> a list of Homebrew packages and agent skills, replaces `~/.claude/CLAUDE.md`
> with the one from `jablonkai/agent-tools` (your version is kept as
> `CLAUDE.md.bak`), and clears caches with `mo clean` ([Mole](https://mole.fit)
> is on that package list). Preview it with `manul --dry-run` and
> [set your own config](#configuration) first.

`--dry-run` prints the commands without running them. For example, for two steps:

```console
$ manul --dry-run rust npm-tools

────────────────────────────────────────────────────────────────────────
▶ [1] Rust toolchains: rustup update (Cargo binaries: cargo-tools)
────────────────────────────────────────────────────────────────────────
[dry-run] $ rustup update

────────────────────────────────────────────────────────────────────────
▶ [2] npm tools: install/update configured global npm packages
────────────────────────────────────────────────────────────────────────
[dry-run] $ npm install --global ctx7@latest
[dry-run] $ npm install --global @playwright/cli@latest

────────────────────────────────────────────────────────────────────────
Summary
────────────────────────────────────────────────────────────────────────
  ➜ rustup update (dry-run)
  ➜ npm update ctx7 (ctx7@latest) (dry-run)
  ➜ npm update @playwright/cli (@playwright/cli@latest) (dry-run)
────────────────────────────────────────────────────────────────────────
  0 ok · 0 failed · 0 skipped · 3 dry-run
────────────────────────────────────────────────────────────────────────
```

Drop `--dry-run` to run them.

## Usage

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

## Configuration

Run `manul config` to create `~/.config/manul/config.toml` and open it in your
editor, and `manul config --check` to validate it. Each setting replaces its
built-in default. A starting point that swaps the author's choices for yours:

```toml
enabled_groups = ["base"]   # skill groups to install; [] for none
agents = []                 # don't sync custom Claude Code agents

steps = [
  { id = "claude-md", enabled = false }, # keep my own ~/.claude/CLAUDE.md
  { id = "mo-clean", enabled = false },  # don't delete caches
]

[brew]
taps = []
brews = ["jq", "ffmpeg"]
casks = ["visual-studio-code"]
```

Listed steps run first, in the given order; unlisted steps follow in their
built-in order and keep their default enablement. The built-in skill groups are
`base`, `kmp`, `android`, `flutter`, `firebase`, `obsidian`, `genai` and `video`.

`manul brew install jq` installs a package and adds it to the config in one go;
`manul brew drift` lists installed packages the config doesn't mention yet.

[`config.example.toml`](config.example.toml) documents every key. See the
[configuration reference](docs/configuration.md) for validation, Homebrew
package management and environment variables.

## Steps

`manul --list` prints the steps in the order they run. Opt-in steps run only
when enabled in the config or named on the command line.

| Step | Default | What it does |
|---|---|---|
| `self` | yes | Updates manul from its latest GitHub Release. |
| `chezmoi` | opt-in | Pulls and applies chezmoi-managed dotfiles. |
| `brew-install` | yes | Installs missing configured Homebrew and companion packages. |
| `brew-update` | yes | Refreshes Homebrew and lists outdated packages. |
| `brew-upgrade` | yes | Upgrades formulae. |
| `brew-casks` | opt-in | Upgrades casks. |
| `brew-mas`, `brew-vscode`, `brew-whalebrew` | yes | Update configured Mac App Store apps, VS Code extensions and Whalebrew images. |
| `android` | yes | Updates the Android CLI and all installed SDK packages. |
| `android-skills` | yes | Installs and updates Android agent skills. |
| `flutter` | yes | Runs `flutter upgrade --force`, which discards local changes to the SDK itself. |
| `sdk` | yes | Updates SDKMAN and the configured candidates. |
| `xcode` | opt-in | Installs and selects the configured Xcode version. |
| `rust` | yes | Runs `rustup update`. |
| `cargo-tools` | opt-in | Installs and updates configured Cargo binaries. |
| `npm-tools`, `uv-tools` | yes | Install and update configured global npm and uv tools. |
| `pipx` | yes | Upgrades all pipx packages. |
| `mise-projects` | opt-in | Runs `mise install` in registered projects. |
| `gh-ext` | yes | Upgrades GitHub CLI extensions. |
| `skills` | yes | Installs and updates global agent skills. |
| `projects` | yes | Refreshes the skills of registered projects. |
| `agents`, `claude-md` | yes | Sync custom agents and the global `CLAUDE.md` from `source_repo`. |
| `mo-clean`, `mo-optimize` | yes | Run `mo clean` (deletes caches, logs and app leftovers) and `mo optimize`. |
| `cleanmymac-clean`, `cleanmymac-optimize` | yes | Run the CleanMyMac CLI cleanup, with its own confirmation, and maintenance tasks. |
| `macos` | yes | Lists pending macOS updates; never installs them. |
| `brew-autoremove`, `brew-cleanup`, `brew-doctor` | opt-in | Remove orphaned dependencies, clear downloads, run diagnostics. |
| `cleanup` | opt-in | Clears package-manager and developer caches. |
| `mo-purge`, `cleanmymac-purge` | opt-in | Remove project build artifacts. |
| `mo-installer` | opt-in | Removes downloaded installer files. |

`brew` is an alias for all `brew-*` steps: `--skip brew` skips them all, while
`--only brew` still leaves out the ones the config disables.

The [steps reference](docs/steps.md) covers the exact commands and settings of
each step.

## Project skills

A project lists the agent skills it needs in a `.manul.conf` file in its root:

```bash
SKILL_GROUPS=(flutter firebase)
EXTRA_SKILLS=("owner/repo|skills/my-skill")
TARGETS=(claude-code universal)
```

```bash
manul project init      # create .manul.conf and register the project
manul project refresh   # install and update its skills
```

After that, every normal run refreshes the project's skills. The file looks like
Bash but is only parsed, never executed, and only registered projects are
touched: in an unregistered one, manul asks before registering it.

See the [skills and projects reference](docs/skills.md) for skill entries,
version pinning, supported agents, pruning and pre-commit hooks.

## Bootstrap and security

`manul init` sets up a new machine: it installs missing tools, then continues
with the normal run. If your manul config lives in a chezmoi dotfiles
repository, start from there:

```bash
manul init --chezmoi-repo git@github.com:user/dotfiles.git
```

Remote installers are downloaded, optionally checked against SHA-256 pins
(`manul pins` prints the current ones) and syntax-checked before they run.
Self-updates are verified by checksum and, when `gh` is logged in, by GitHub
build provenance; `manul self rollback` restores the previous binary. Details
are in [bootstrap, self-update and security](docs/bootstrap.md).

## Development

See [CONTRIBUTING.md](CONTRIBUTING.md) for the code layout, checks and release
process, and [CHANGELOG.md](CHANGELOG.md) for notable changes per release.

## License

MIT — see [LICENSE](LICENSE).
