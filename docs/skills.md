# Skills and projects reference

## `.manul.conf`

Projects declare their skill requirements in a safe, literal-only
`.manul.conf`. manul never sources or executes it, and refuses a file larger
than 64 KiB (or not valid UTF-8) with an error for that project:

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

## How skills are installed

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

## Orphaned global skills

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

## Skill entries and targets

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

## Project commands and registration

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

## Pre-commit hooks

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
