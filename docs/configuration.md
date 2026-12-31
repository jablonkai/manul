# Configuration reference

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
config disablement; steps selected through the `brew` alias do not. Without a `steps` setting, the recommended order and
enablement from `config.example.toml` are used.

See [`config.example.toml`](../config.example.toml) for every supported key. The legacy
`[brew].packages` key remains readable and is migrated to typed `brews` and
`casks` lists (using Homebrew metadata, not just current install state) when
a brew subcommand next saves the file. Entries Homebrew can't resolve are
kept under `[brew].unresolved_packages` instead of being guessed into the
wrong list.

## Sources and install locations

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

## Homebrew packages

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

## Homebrew drift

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

## Environment variables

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
