#!/usr/bin/env bash
# manul — updates all dev tooling on this machine and keeps agent skills in
# sync, globally and per project. Each step is visually separated; failures in
# one step do not abort the rest. Run `manul --help` for options.
#
# GENERATED FILE — assembled from src/*.sh by ./build.sh. Do not edit this
# file directly; edit the module in src/ and rerun ./build.sh.

set -u

# Semver; bump in any PR that changes user-facing behavior. Releases are
# tagged vX.Y.Z on main to match (see README "Versioning and releases").
MANUL_VERSION="0.2.5"
readonly MANUL_VERSION

# =========================================================================
# DEFAULT CONFIG
# Everything in this section can be overridden from the user config:
# ${MANUL_CONFIG_DIR:-~/.config/manul}/config.toml — created and opened by
# `manul config`. TOML keys map onto these variables (skill_targets →
# SKILL_TARGETS, [skill_groups] → SKILL_GROUP_*); see load_user_config_toml.
# Step order and the step implementations stay script-owned. Must stay
# bash 3.2 compatible (init runs pre-Homebrew).
# =========================================================================

# Target agents every skill gets installed into globally. Values are passed to
# the skills.sh CLI's `--agent` flag (which owns the on-disk placement:
# a canonical copy in ~/.agents/skills, symlinked into each agent's dir).
# manul maps `common` → `universal` (skills.sh's name for ~/.agents/skills);
# any other name passes through, so any skills.sh-supported agent works here.
SKILL_TARGETS=(
  "claude-code"
  "antigravity"
  "common"
)

# Custom Claude Code subagents to sync from $SOURCE_REPO
# ($AGENTS_PATH/<name>.agent.md → ~/.claude/agents/<name>.md). See do_agents.
AGENTS=(
  "delegate-scout"
  "flutter-dev"
  "ios-macos-dev"
  "kmp-compose-dev"
  "skill-smith"
  "ultra-data"
)

# ---------- skill groups ----------
# Skill groups are defined in repo-local config.local.toml instead of being
# hard-coded into the script. This file is loaded before the user config so
# the repo can ship default groups and sample config values.
GROUP_IDS=()

# Groups installed globally (into SKILL_TARGETS) by the skills and
# android-skills steps. Default values are defined in config.local.toml.
ENABLED_GROUPS=()

# One-off skill entries outside any group (same prefixed format as groups).
EXTRA_SKILLS=()

# ---------- step parameters ----------
# Step ids skipped by default. A step explicitly requested via --only or as a
# positional argument still runs. Homebrew cask upgrades, Homebrew cleanup,
# Homebrew diagnostics, and the general cache cleanup are opt-in.
SKIP_STEPS=(brew-casks brew-cleanup brew-doctor cleanup)

# Android SDK packages `manul init` installs. Bump the API level here when a
# newer stable platform is needed.
ANDROID_SDK_PACKAGES=(platform-tools emulator platforms/android-35 build-tools/35.0.0)

# Homebrew taps, formulae, and casks kept installed by the normal
# `brew-install` step. BREW_PACKAGES only holds entries loaded from the legacy
# unified `packages` key until the config is next saved.
BREW_TAPS=()
BREW_BREWS=()
BREW_CASKS=()
BREW_PACKAGES=()

# Where the Flutter SDK gets extracted (matches the existing machine layout).
FLUTTER_DIR="$HOME/Utils/flutter"

# Source repo for the custom-agents and global-CLAUDE.md sync steps.
SOURCE_REPO="jablonkai/agent-tools"
AGENTS_PATH="agents"
CLAUDE_MD_PATH="instructions/CLAUDE.md"

# Where manul itself lives. The `self` step updates the installed copy at
# MANUL_INSTALL_PATH from the default branch of MANUL_REPO (manul.sh is the
# source of truth there — note this is manul's own repo, not $SOURCE_REPO).
# MANUL_INSTALL_PATH matches the README install: cp manul.sh /usr/local/bin/manul.
MANUL_REPO="jablonkai/manul"
MANUL_INSTALL_PATH="/usr/local/bin/manul"

# GitHub repo backing `android:NAME` skill entries. skills.sh selects the
# skill by name from this repo (it discovers the deep nested paths itself).
ANDROID_SKILLS_REPO="android/skills"

# Packages `manul init` installs via Homebrew. Format: "CMD|PACKAGE" —
# PACKAGE is installed when CMD is missing. `mo` is tw93's mole (shadows
# core/mole); node ships npm (needed for the npm installs in init).
INIT_BREW_FORMULAS=(
  "node|node"
  "pipx|pipx"
  "uv|uv"
  "gh|gh"
  "mo|tw93/tap/mole"
  "opencode|opencode"
  "kilo|kilo-org/tap/kilo"
  "rtk|rtk"
)
INIT_BREW_CASKS=(
  "claude|claude-code"
  "copilot|copilot-cli"
  "codex|codex"
  "agy|antigravity-cli"
  "cursor-agent|cursor-cli"
  "kiro-cli|kiro-cli"
)

# rtk agent wiring for `manul init`. Format: "LABEL|CMD|RTK_INIT_ARGS"
# (args are space-separated). --auto-patch keeps the run unattended; --codex
# rejects --auto-patch, so it's omitted there. Only agents rtk can configure
# *globally* belong here — Antigravity and Kilo Code are project-scoped in rtk
# and Kiro isn't supported.
RTK_AGENTS=(
  "Claude Code|claude|--global --auto-patch"
  "Cursor|cursor-agent|--agent cursor --global --auto-patch"
  "OpenCode|opencode|--opencode --global --auto-patch"
  "Codex|codex|--codex --global"
  "Copilot|copilot|--copilot --global --auto-patch"
)

# ======================== end of DEFAULT CONFIG ==========================

# ---------- config loading ----------
# The user config is TOML, read by a minimal bash 3.2 parser (no external
# dependencies — init runs pre-Homebrew). Supported subset: full-line and
# trailing # comments, `key = "string"`, `key = ["a", "b"]` (multi-line OK),
# and [section] tables. No escape sequences or other TOML types; values must
# not contain double quotes, and array items must not contain `]`.

_toml_err() {  # file lineno message
  printf 'manul: %s:%s: %s\n' "$1" "$2" "$3" >&2
}

# Extracts the double-quoted items of an array body into TOML_ITEMS[].
# Returns 1 when anything but quoted strings, commas, whitespace remains.
_toml_parse_items() {  # body
  local rest="$1" re_item='^[[:space:],]*"([^"]*)"' re_end='^[[:space:],]*$'
  TOML_ITEMS=()
  while [[ "$rest" =~ $re_item ]]; do
    TOML_ITEMS+=("${BASH_REMATCH[1]}")
    rest="${rest:${#BASH_REMATCH[0]}}"
  done
  [[ "$rest" =~ $re_end ]]
}

_toml_is_top_level_key() {  # key
  case "$1" in
    skill_targets|agents|enabled_groups|extra_skills|skip_steps|\
    android_sdk_packages|init_brew_formulas|init_brew_casks|rtk_agents|\
    pin_sha256|flutter_dir|source_repo|agents_path|claude_md_path|\
    manul_repo|manul_install_path) return 0 ;;
  esac
  return 1
}

# Applies one parsed config entry to the DEFAULT CONFIG variables above.
# Unknown keys/sections are errors so typos don't get silently ignored.
# For kind=array the items arrive via TOML_ITEMS[].
_toml_apply() {  # file lineno section key kind value
  local file="$1" lineno="$2" section="$3" key="$4" kind="$5" value="$6"
  local array_var="" scalar_var="" append=0 known gid item quoted=""
  local re_group='^[a-z][a-z0-9_]*$'
  local re_brew_package='^[A-Za-z0-9][A-Za-z0-9@+._/-]*$'
  case "$section" in
    "")
      case "$key" in
        skill_targets)        array_var=SKILL_TARGETS ;;
        agents)               array_var=AGENTS ;;
        enabled_groups)       array_var=ENABLED_GROUPS ;;
        extra_skills)         array_var=EXTRA_SKILLS ;;
        skip_steps)           array_var=SKIP_STEPS ;;
        android_sdk_packages) array_var=ANDROID_SDK_PACKAGES ;;
        init_brew_formulas)   array_var=INIT_BREW_FORMULAS ;;
        init_brew_casks)      array_var=INIT_BREW_CASKS ;;
        rtk_agents)           array_var=RTK_AGENTS ;;
        pin_sha256)           array_var=MANUL_PIN_SHA256 ;;
        flutter_dir)          scalar_var=FLUTTER_DIR ;;
        source_repo)          scalar_var=SOURCE_REPO ;;
        agents_path)          scalar_var=AGENTS_PATH ;;
        claude_md_path)       scalar_var=CLAUDE_MD_PATH ;;
        manul_repo)           scalar_var=MANUL_REPO ;;
        manul_install_path)   scalar_var=MANUL_INSTALL_PATH ;;
        *) _toml_err "$file" "$lineno" "unknown key '$key'"; return 1 ;;
      esac
      ;;
    skill_groups|skill_groups_extra)
      if [[ ! "$key" =~ $re_group ]]; then
        _toml_err "$file" "$lineno" "group name '$key' must be lowercase letters, digits, _"
        return 1
      fi
      array_var="SKILL_GROUP_$key"
      [[ "$section" == "skill_groups_extra" ]] && append=1
      known=0
      for gid in ${GROUP_IDS[@]+"${GROUP_IDS[@]}"}; do
        [[ "$gid" == "$key" ]] && known=1
      done
      [[ "$known" -eq 0 ]] && GROUP_IDS+=("$key")
      ;;
    brew)
      case "$key" in
        taps) BREW_PACKAGES=(); array_var=BREW_TAPS ;;
        brews|formulas) BREW_PACKAGES=(); array_var=BREW_BREWS ;;
        casks) BREW_PACKAGES=(); array_var=BREW_CASKS ;;
        # Compatibility with the former unified config shape. The next
        # `manul brew install/uninstall` rewrites it into typed lists.
        packages)
          BREW_TAPS=()
          BREW_BREWS=()
          BREW_CASKS=()
          array_var=BREW_PACKAGES
          ;;
        *) _toml_err "$file" "$lineno" "unknown key '$key' in [brew]"; return 1 ;;
      esac
      ;;
  esac

  if [[ -n "$scalar_var" ]]; then
    if [[ "$kind" != "scalar" ]]; then
      _toml_err "$file" "$lineno" "'$key' expects a \"string\", not an array"
      return 1
    fi
    # shellcheck disable=SC2088  # matching a literal leading ~, then expanding it
    case "$value" in
      "~")   value="$HOME" ;;
      "~/"*) value="$HOME/${value:2}" ;;
    esac
    printf -v "$scalar_var" '%s' "$value"
  else
    if [[ "$kind" != "array" ]]; then
      _toml_err "$file" "$lineno" "'$key' expects an array, not a \"string\""
      return 1
    fi
    for item in ${TOML_ITEMS[@]+"${TOML_ITEMS[@]}"}; do
      if [[ "$section" == "brew" && ! "$item" =~ $re_brew_package ]]; then
        _toml_err "$file" "$lineno" "invalid Homebrew package name '$item'"
        return 1
      fi
      quoted="$quoted'${item//\'/\'\\\'\'}' "
    done
    # array_var comes from the whitelist above / a validated group name.
    if [[ "$append" -eq 1 ]]; then
      eval "$array_var+=($quoted)"
    else
      eval "$array_var=($quoted)"
    fi
  fi
}

# Loads the user config. Top-level keys map onto the DEFAULT CONFIG
# variables (skill_targets → SKILL_TARGETS, …, pin_sha256 →
# MANUL_PIN_SHA256); scalars support a leading `~`. [skill_groups] entries
# replace or define SKILL_GROUP_<name> (new names are auto-registered in
# GROUP_IDS); [skill_groups_extra] entries append to a group instead. The
# [brew] table configures taps, formulae, and casks kept installed by
# `brew-install`.
# shellcheck disable=SC2094  # $file is only read; its name goes into messages
load_user_config_toml() {  # file
  local file="$1" lineno=0 section="" line key rhs body trailing
  local arr_key="" arr_buf="" arr_line=0
  local re_comment='^(([^"#]|"[^"]*")*)#'
  local re_blank='^[[:space:]]*$'
  local re_section='^[[:space:]]*\[([A-Za-z0-9_-]+)\][[:space:]]*$'
  local re_kv='^[[:space:]]*([A-Za-z0-9_-]+)[[:space:]]*=[[:space:]]*(.*)$'
  local re_scalar='^"([^"]*)"[[:space:]]*$'

  while IFS= read -r line || [[ -n "$line" ]]; do
    lineno=$((lineno + 1))
    [[ "$line" =~ $re_comment ]] && line="${BASH_REMATCH[1]}"

    if [[ -n "$arr_key" ]]; then  # inside a multi-line array
      case "$line" in
        *"]"*)
          body="$arr_buf ${line%]*}"
          trailing="${line##*]}"
          if [[ ! "$trailing" =~ $re_blank ]]; then
            _toml_err "$file" "$lineno" "unexpected text after ']'"
            return 1
          fi
          if ! _toml_parse_items "$body"; then
            _toml_err "$file" "$arr_line" "cannot parse array '$arr_key' (only \"quoted\" items are supported)"
            return 1
          fi
          _toml_apply "$file" "$arr_line" "$section" "$arr_key" array "" || return 1
          arr_key="" arr_buf=""
          ;;
        *) arr_buf="$arr_buf $line" ;;
      esac
      continue
    fi

    [[ "$line" =~ $re_blank ]] && continue

    if [[ "$line" =~ $re_section ]]; then
      section="${BASH_REMATCH[1]}"
      case "$section" in
        brew|skill_groups|skill_groups_extra) ;;
        *) _toml_err "$file" "$lineno" "unknown section [$section]"; return 1 ;;
      esac
      continue
    fi

    if [[ "$line" =~ $re_kv ]]; then
      key="${BASH_REMATCH[1]}"
      rhs="${BASH_REMATCH[2]}"
      # Recover configs where [brew] was inserted before remaining top-level
      # keys. TOML normally keeps them in [brew], but older manul output could
      # create this ordering; treat the first known root key as ending [brew].
      if [[ "$section" == "brew" ]] && _toml_is_top_level_key "$key"; then
        section=""
      fi
      if [[ "$rhs" == "["* ]]; then
        rhs="${rhs#\[}"
        case "$rhs" in
          *"]"*)
            body="${rhs%]*}"
            trailing="${rhs##*]}"
            if [[ ! "$trailing" =~ $re_blank ]]; then
              _toml_err "$file" "$lineno" "unexpected text after ']'"
              return 1
            fi
            if ! _toml_parse_items "$body"; then
              _toml_err "$file" "$lineno" "cannot parse array '$key' (only \"quoted\" items are supported)"
              return 1
            fi
            _toml_apply "$file" "$lineno" "$section" "$key" array "" || return 1
            ;;
          *) arr_key="$key" arr_buf="$rhs" arr_line=$lineno ;;
        esac
      elif [[ "$rhs" =~ $re_scalar ]]; then
        _toml_apply "$file" "$lineno" "$section" "$key" scalar "${BASH_REMATCH[1]}" || return 1
      else
        _toml_err "$file" "$lineno" "cannot parse value of '$key' (only \"strings\" and [\"arrays\"] are supported)"
        return 1
      fi
      continue
    fi

    _toml_err "$file" "$lineno" "cannot parse line"
    return 1
  done < "$file"

  if [[ -n "$arr_key" ]]; then
    _toml_err "$file" "$arr_line" "unterminated array '$arr_key'"
    return 1
  fi
  return 0
}

MANUL_CONFIG_DIR="${MANUL_CONFIG_DIR:-$HOME/.config/manul}"
USER_CONFIG="$MANUL_CONFIG_DIR/config.toml"
REGISTRY_FILE="$MANUL_CONFIG_DIR/projects"
PROJECT_CONF_NAME=".manul.conf"
DEFAULT_PROJECT_TARGETS=(claude-code agents)
REPO_CONFIG="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/config.local.toml"

if [[ -f "$REPO_CONFIG" ]]; then
  load_user_config_toml "$REPO_CONFIG" || exit 1
fi

if [[ -f "$USER_CONFIG" ]]; then
  load_user_config_toml "$USER_CONFIG" || exit 1
elif [[ -f "$MANUL_CONFIG_DIR/config.sh" ]]; then
  printf "manul: WARNING: legacy config at %s is no longer loaded — migrate it to %s ('manul config' creates a template)\n" \
    "$MANUL_CONFIG_DIR/config.sh" "$USER_CONFIG" >&2
fi

# ---------- skill resolution ----------
# group_entries <group> — fills GROUP_ENTRIES[] from SKILL_GROUP_<group>.
# bash 3.2 has no namerefs, hence the eval indirection (same as add_csv).
GROUP_ENTRIES=()
group_entries() {
  GROUP_ENTRIES=()
  [[ "$1" =~ ^[a-zA-Z_][a-zA-Z0-9_]*$ ]] || return 1
  declare -p "SKILL_GROUP_$1" >/dev/null 2>&1 || return 1
  eval "GROUP_ENTRIES=(\${SKILL_GROUP_$1[@]+\"\${SKILL_GROUP_$1[@]}\"})"
}

# resolve_skills <group>... [-- <entry>...] — expands groups plus extra
# entries, dedupes, and splits by prefix into RESOLVED_GH_SKILLS[]
# ("REPO|SKILL_PATH") and RESOLVED_ANDROID_SKILLS[] (skill names).
RESOLVED_GH_SKILLS=()
RESOLVED_ANDROID_SKILLS=()
resolve_skills() {
  RESOLVED_GH_SKILLS=()
  RESOLVED_ANDROID_SKILLS=()
  local entries=() seen=() e s dup spec repo path name
  while [[ $# -gt 0 && "$1" != "--" ]]; do
    if ! group_entries "$1"; then
      echo "error: unknown skill group: $1" >&2
      return 1
    fi
    entries+=(${GROUP_ENTRIES[@]+"${GROUP_ENTRIES[@]}"})
    shift
  done
  [[ "${1:-}" == "--" ]] && shift
  while [[ $# -gt 0 ]]; do entries+=("$1"); shift; done
  for e in ${entries[@]+"${entries[@]}"}; do
    dup=0
    for s in ${seen[@]+"${seen[@]}"}; do [[ "$s" == "$e" ]] && { dup=1; break; }; done
    ((dup)) && continue
    seen+=("$e")
    # Enforce entry shape before use: entries may come from an untrusted
    # .manul.conf, and flag-shaped values ("gh:-x|--dir", "android:-rf")
    # would otherwise be injected as options into the gh/android CLIs.
    case "$e" in
      gh:*)
        spec="${e#gh:}"
        repo="${spec%%|*}"
        path="${spec#*|}"
        if [[ "$spec" != *"|"* || ! "$repo" =~ ^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$ \
            || -z "$path" || "$path" == -* ]]; then
          echo "warning: skipping malformed gh: skill entry: $e" >&2
          continue
        fi
        RESOLVED_GH_SKILLS+=("$spec")
        ;;
      android:*)
        name="${e#android:}"
        if [[ -z "$name" || "$name" == -* ]]; then
          echo "warning: skipping malformed android: skill entry: $e" >&2
          continue
        fi
        RESOLVED_ANDROID_SKILLS+=("$name")
        ;;
      *) echo "warning: skipping skill entry with unknown prefix: $e" >&2 ;;
    esac
  done
  return 0
}

# gh_skill_repos — fills SKILL_REPOS[] with the unique repos referenced in
# RESOLVED_GH_SKILLS ("REPO|SKILL_PATH"), preserving first-seen order.
SKILL_REPOS=()
gh_skill_repos() {
  SKILL_REPOS=()
  local entry repo r seen
  for entry in ${RESOLVED_GH_SKILLS[@]+"${RESOLVED_GH_SKILLS[@]}"}; do
    repo="${entry%%|*}"
    seen=0
    for r in ${SKILL_REPOS[@]+"${SKILL_REPOS[@]}"}; do [[ "$r" == "$repo" ]] && { seen=1; break; }; done
    ((seen)) || SKILL_REPOS+=("$repo")
  done
}

# gh_skill_names <repo> — fills SKILL_NAMES[] with the skill names (the
# SKILL_PATH basenames, which skills.sh matches on) for one repo.
SKILL_NAMES=()
gh_skill_names() {  # repo
  SKILL_NAMES=()
  local entry path
  for entry in ${RESOLVED_GH_SKILLS[@]+"${RESOLVED_GH_SKILLS[@]}"}; do
    [[ "${entry%%|*}" == "$1" ]] || continue
    path="${entry#*|}"
    SKILL_NAMES+=("${path##*/}")
  done
}

# Force Homebrew to emit its progress output even when stdout isn't
# attached to an interactive terminal (e.g. when the script is piped).
export HOMEBREW_COLOR=1
export HOMEBREW_NO_ENV_HINTS=1

# ---------- pretty printing ----------
# Colors only when stdout is a terminal and NO_COLOR is unset/empty
# (https://no-color.org). Piped/redirected output stays free of escapes.
if [[ -t 1 && -z "${NO_COLOR:-}" ]]; then
  BOLD=$'\033[1m'
  GREEN=$'\033[32m'
  RED=$'\033[31m'
  YELLOW=$'\033[33m'
  DIM=$'\033[2m'
  RESET=$'\033[0m'

  # Brand colors (256-color ANSI, approximating official palettes)
  C_HOMEBREW=$'\033[38;5;215m'   # amber/orange
  C_ANDROID=$'\033[38;5;41m'     # green (#3DDC84)
  C_FLUTTER=$'\033[38;5;39m'     # blue (#13B9FD)
  C_SDKMAN=$'\033[38;5;99m'      # violet (Kotlin #7F52FF)
  C_RUST=$'\033[38;5;166m'       # rust orange (#CE422B)
  C_PYTHON=$'\033[38;5;220m'     # python yellow
  C_GITHUB=$'\033[38;5;141m'     # purple/violet
  C_SKILLS=$'\033[38;5;51m'      # cyan (agent-tools)
  C_MO=$'\033[38;5;201m'         # magenta
  C_APPLE=$'\033[38;5;250m'      # silver/gray
  C_INIT=$'\033[38;5;48m'        # spring green (bootstrap)
else
  BOLD="" GREEN="" RED="" YELLOW="" DIM="" RESET=""
  C_HOMEBREW="" C_ANDROID="" C_FLUTTER="" C_SDKMAN="" C_RUST=""
  C_PYTHON="" C_GITHUB="" C_SKILLS="" C_MO="" C_APPLE="" C_INIT=""
fi

# ---------- step registry ----------
# Ordered list of steps. Format: "ID|COLOR_VAR|TITLE"
# The ID is what the user passes to --only/--skip (and as positional args).
# Each ID maps to a function named do_<id> (hyphens → underscores).
STEPS=(
  "self|C_INIT|manul: self-update from ${MANUL_REPO}"
  "brew-install|C_HOMEBREW|Homebrew: install configured taps, formulae, and casks"
  "brew-update|C_HOMEBREW|Homebrew: refresh metadata and show outdated packages"
  "brew-upgrade|C_HOMEBREW|Homebrew: upgrade formulae"
  "brew-casks|C_HOMEBREW|Homebrew: upgrade casks"
  "brew-cleanup|C_HOMEBREW|Homebrew: remove all cached downloads"
  "brew-doctor|C_HOMEBREW|Homebrew: run diagnostic checks"
  "android|C_ANDROID|Android: CLI update + SDK packages update"
  "android-skills|C_ANDROID|Android skills: install/update via skills.sh"
  "flutter|C_FLUTTER|Flutter: upgrade"
  "sdk|C_SDKMAN|SDKMAN: selfupdate + update + upgrade + install/upgrade + warm-up kotlintoolchain"
  "rust|C_RUST|Rust toolchain: rustup update"
  "pipx|C_PYTHON|pipx: upgrade all packages"
  "gh-ext|C_GITHUB|GitHub CLI extensions: upgrade all"
  "skills|C_SKILLS|Agent skills: install/update via skills.sh"
  "projects|C_SKILLS|Project skills: refresh registered projects (.manul.conf)"
  "agents|C_SKILLS|Custom agents: sync from ${SOURCE_REPO}"
  "claude-md|C_SKILLS|Global CLAUDE.md: sync from ${SOURCE_REPO}"
  "cleanup|C_APPLE|Cleanup: npm/pnpm cache + Library/Caches"
  "mo-clean|C_MO|mo: clean"
  "mo-optimize|C_MO|mo: optimize"
  "macos|C_APPLE|macOS system updates (check only)"
)

STEP_NUM=0
CURRENT_COLOR="$DIM"
declare -a RESULTS=()
DRY_RUN=0
FAILED=0
LAST_RUN_STATUS=0
BREW_PACKAGES_CHECKED=0

hr() {
  local color="${1:-$DIM}"
  printf '%s────────────────────────────────────────────────────────────────────────%s\n' "$color" "${RESET}"
}

step() {
  local color="$1"; shift
  local title="$1"
  CURRENT_COLOR="$color"
  STEP_NUM=$((STEP_NUM + 1))
  echo
  hr "$color"
  printf '%s%s▶ [%d] %s%s\n' "${BOLD}" "$color" "$STEP_NUM" "$title" "${RESET}"
  hr "$color"
}

run() {
  local label="$1"; shift
  local start end dur status
  LAST_RUN_STATUS=0
  if ((DRY_RUN)); then
    printf '%s[dry-run]%s %s$ %s%s\n' "${YELLOW}" "${RESET}" "${DIM}" "$*" "${RESET}"
    ((${RUN_SUPPRESS_SUMMARY:-0})) \
      || RESULTS+=("${YELLOW}➜${RESET} ${CURRENT_COLOR}${label}${RESET} ${DIM}(dry-run)${RESET}")
    return 0
  fi
  printf '%s$ %s%s\n' "${DIM}" "$*" "${RESET}"
  start=$(date +%s)
  "$@"
  local rc=$?
  LAST_RUN_STATUS=$rc
  if [[ "$rc" == "0" ]]; then status="ok"; else status="fail"; fi
  end=$(date +%s)
  dur=$((end - start))
  if [[ "$status" == "ok" ]]; then
    printf '%s✓ %s%s %s(%ds)%s\n' "${GREEN}" "$label" "${RESET}" "${DIM}" "$dur" "${RESET}"
    ((${RUN_SUPPRESS_SUMMARY:-0})) \
      || RESULTS+=("${GREEN}✓${RESET} ${CURRENT_COLOR}${label}${RESET} ${DIM}(${dur}s)${RESET}")
  else
    FAILED=1
    printf '%s✗ %s%s %s(%ds)%s\n' "${RED}" "$label" "${RESET}" "${DIM}" "$dur" "${RESET}"
    ((${RUN_SUPPRESS_SUMMARY:-0})) \
      || RESULTS+=("${RED}✗${RESET} ${CURRENT_COLOR}${label}${RESET} ${DIM}(${dur}s)${RESET}")
  fi
}

run_no_summary() {
  local RUN_SUPPRESS_SUMMARY=1
  run "$@"
}

skip() {
  local label="$1"
  local reason="$2"
  local no_summary="${3:-}"
  printf '%s⊘ %s — %s%s\n' "${YELLOW}" "$label" "$reason" "${RESET}"
  [[ -z "$no_summary" ]] && RESULTS+=("${YELLOW}⊘${RESET} ${CURRENT_COLOR}${label}${RESET} ${DIM}(skipped: ${reason})${RESET}")
  return 0
}

have() { command -v "$1" >/dev/null 2>&1; }

# Like run(), but only records to RESULTS if the watched directory changed.
# Usage: run_if_changed "label" "/path/to/watch" cmd [args...]
run_if_changed() {
  local label="$1" watch_dir="$2"; shift 2
  local before after start end dur
  if ((DRY_RUN)); then
    printf '%s[dry-run]%s %s$ %s%s\n' "${YELLOW}" "${RESET}" "${DIM}" "$*" "${RESET}"
    RESULTS+=("${YELLOW}➜${RESET} ${CURRENT_COLOR}${label}${RESET} ${DIM}(dry-run)${RESET}")
    return 0
  fi
  before=$(find "$watch_dir" -type f -print0 2>/dev/null | sort -z | xargs -0 shasum 2>/dev/null | shasum | cut -d' ' -f1)
  printf '%s$ %s%s\n' "${DIM}" "$*" "${RESET}"
  start=$(date +%s)
  "$@"
  local rc=$?
  end=$(date +%s)
  dur=$((end - start))
  after=$(find "$watch_dir" -type f -print0 2>/dev/null | sort -z | xargs -0 shasum 2>/dev/null | shasum | cut -d' ' -f1)
  if [[ "$rc" == "0" ]]; then
    printf '%s✓ %s%s %s(%ds)%s\n' "${GREEN}" "$label" "${RESET}" "${DIM}" "$dur" "${RESET}"
    [[ "$before" != "$after" ]] && RESULTS+=("${GREEN}✓${RESET} ${CURRENT_COLOR}${label}${RESET} ${DIM}(${dur}s)${RESET}")
  else
    FAILED=1
    printf '%s✗ %s%s %s(%ds)%s\n' "${RED}" "$label" "${RESET}" "${DIM}" "$dur" "${RESET}"
    RESULTS+=("${RED}✗${RESET} ${CURRENT_COLOR}${label}${RESET} ${DIM}(${dur}s)${RESET}")
  fi
}

# ---------- step implementations ----------

# Updates the installed manul itself ($MANUL_INSTALL_PATH) from the default
# branch of $MANUL_REPO, the same temp-file-then-move way do_agents /
# do_claude_md sync from $SOURCE_REPO — plus a `bash -n` gate so a broken
# download never replaces a working install. Runs first in STEPS so a fresh
# copy lands before the other steps; the already-running process keeps
# executing the old code, though — the update takes effect on the next run.
# ---------- skills.sh CLI helpers ----------
# skills_cli — sets SKILLS_CMD[] to the skills.sh invocation. Prefers a
# globally installed `skills` (installed by `manul init`); falls back to
# `npx`. Returns 1 when neither is available.
SKILLS_CMD=()
skills_cli() {
  if have skills; then
    SKILLS_CMD=(skills)
  elif have npx; then
    SKILLS_CMD=(npx --yes skills@latest)
  else
    SKILLS_CMD=()
    return 1
  fi
  return 0
}

# skills_agents <target>... — maps manul skill targets onto skills.sh agent
# names, deduped into SKILLS_AGENTS[]. skills.sh calls the shared
# ~/.agents/skills location `universal`, so `common` (and the project `agents`
# target) map onto it; other names pass through (skills.sh knows 70+ agents).
SKILLS_AGENTS=()
skills_agents() {  # target...
  SKILLS_AGENTS=()
  local t m s dup
  for t in "$@"; do
    case "$t" in
      common|agents) m=universal ;;
      *)             m="$t" ;;
    esac
    dup=0
    for s in ${SKILLS_AGENTS[@]+"${SKILLS_AGENTS[@]}"}; do
      [[ "$s" == "$m" ]] && { dup=1; break; }
    done
    ((dup)) || SKILLS_AGENTS+=("$m")
  done
}

# skills_add_in <dir> <skills-add-args>... — runs `skills add` inside <dir>
# (skills.sh installs at project scope relative to the CWD). Kept in a
# subshell so the cd does not leak into the rest of the run.
skills_add_in() {  # dir args...
  local dir="$1"; shift
  ( cd "$dir" && "${SKILLS_CMD[@]}" add "$@" )
}

do_self() {
  local label="manul self-update" dest="$MANUL_INSTALL_PATH"

  # Record a failure without run() (the fetch/validate phases run inline so
  # an up-to-date install can be reported as a skip, not a change).
  fail_self() {  # reason
    FAILED=1
    printf '%s✗ %s — %s%s\n' "${RED}" "$label" "$1" "${RESET}"
    RESULTS+=("${RED}✗${RESET} ${CURRENT_COLOR}${label}${RESET} ${DIM}($1)${RESET}")
  }

  if ! have gh; then
    skip "$label" "gh (GitHub CLI) not installed"
    return
  fi
  if [[ ! -f "$dest" ]]; then
    skip "$label" "no installed copy at $dest"
    return
  fi
  # Only the installed copy updates itself — a checkout run as ./manul.sh
  # must never overwrite the installed binary with itself.
  if [[ ! "$0" -ef "$dest" ]]; then
    skip "$label" "running $0, not the installed $dest"
    return
  fi

  local tmp
  tmp=$(mktemp) || { fail_self "mktemp failed"; return; }

  # Fetch to a temp file first (read-only, so it also runs under --dry-run;
  # only the install below is guarded). Uses 'gh' for authenticated access,
  # like the other sync steps.
  if ! { gh api "repos/${MANUL_REPO}/contents/manul.sh" --jq '.content' \
           | base64 -d > "$tmp" 2>/dev/null && [[ -s "$tmp" ]]; }; then
    rm -f "$tmp"
    fail_self "fetch from ${MANUL_REPO} failed"
    return
  fi

  # Never move a script that does not even parse over the installed copy.
  if ! bash -n "$tmp" 2>/dev/null; then
    rm -f "$tmp"
    fail_self "fetched manul.sh failed 'bash -n' validation — keeping installed copy"
    return
  fi

  if cmp -s "$tmp" "$dest"; then
    rm -f "$tmp"
    skip "$label" "already up to date"
    return
  fi

  install_self() { chmod +x "$tmp" && mv "$tmp" "$dest"; }
  run "$label → $dest" install_self
  ((DRY_RUN)) && rm -f "$tmp"  # run() skipped install_self, drop the download
  return 0
}

install_configured_brew_packages() {
  if ! have brew; then
    skip "brew install" "Homebrew not installed"
    return
  fi
  if ((${#BREW_TAPS[@]} + ${#BREW_BREWS[@]} + ${#BREW_CASKS[@]} + ${#BREW_PACKAGES[@]} == 0)); then
    skip "brew install" "no packages configured"
    return
  fi

  local kind package kind_package installed_text existing_text failed_text would_text
  local installed=() existing=() failed_packages=() would_install=()
  BREW_PACKAGES_CHECKED=1
  local configured=()
  for package in ${BREW_TAPS[@]+"${BREW_TAPS[@]}"}; do configured+=("tap|$package"); done
  for package in ${BREW_BREWS[@]+"${BREW_BREWS[@]}"}; do configured+=("brew|$package"); done
  for package in ${BREW_CASKS[@]+"${BREW_CASKS[@]}"}; do configured+=("cask|$package"); done
  for package in ${BREW_PACKAGES[@]+"${BREW_PACKAGES[@]}"}; do configured+=("package|$package"); done

  for kind_package in ${configured[@]+"${configured[@]}"}; do
    kind="${kind_package%%|*}"
    package="${kind_package#*|}"
    if brew_configured_item_installed "$kind" "$package"; then
      skip "brew $kind $package" "already installed" "no_summary"
      existing+=("$package")
    else
      case "$kind" in
        tap)  run_no_summary "brew tap $package" brew tap "$package" ;;
        brew) run_no_summary "brew install --formula $package" brew install --formula "$package" ;;
        cask) run_no_summary "brew install --cask $package" brew install --cask "$package" ;;
        *)    run_no_summary "brew install $package" brew install "$package" ;;
      esac
      if ((DRY_RUN)); then
        would_install+=("$package")
      elif ((LAST_RUN_STATUS == 0)); then
        installed+=("$package")
      else
        failed_packages+=("$package")
      fi
      hash -r 2>/dev/null
    fi
  done

  installed_text=$(brew_list_text ${installed[@]+"${installed[@]}"})
  existing_text=$(brew_list_text ${existing[@]+"${existing[@]}"})
  if ((${#installed[@]})); then
    RESULTS+=("${GREEN}✓${RESET} ${CURRENT_COLOR}brew installed: ${installed_text}${RESET}")
  else
    RESULTS+=("${YELLOW}⊘${RESET} ${CURRENT_COLOR}brew installed: none${RESET}")
  fi
  if ((${#existing[@]})); then
    RESULTS+=("${YELLOW}⊘${RESET} ${CURRENT_COLOR}brew already installed: ${existing_text}${RESET}")
  else
    RESULTS+=("${YELLOW}⊘${RESET} ${CURRENT_COLOR}brew already installed: none${RESET}")
  fi
  if ((${#would_install[@]})); then
    would_text=$(brew_list_text ${would_install[@]+"${would_install[@]}"})
    RESULTS+=("${YELLOW}➜${RESET} ${CURRENT_COLOR}brew would install: ${would_text}${RESET} ${DIM}(dry-run)${RESET}")
  fi
  if ((${#failed_packages[@]})); then
    failed_text=$(brew_list_text ${failed_packages[@]+"${failed_packages[@]}"})
    RESULTS+=("${RED}✗${RESET} ${CURRENT_COLOR}brew install failed: ${failed_text}${RESET}")
  fi
}

do_brew_install() {
  if ((BREW_PACKAGES_CHECKED)); then
    skip "brew install" "already handled by init" "no_summary"
    return
  fi
  install_configured_brew_packages
}

brew_package_installed() {  # package
  brew list --formula "$1" >/dev/null 2>&1 \
    || brew list --cask "$1" >/dev/null 2>&1
}

brew_configured_item_installed() {  # kind name
  case "$1" in
    tap)  brew tap | grep -Fxq -- "$2" ;;
    brew) brew list --formula "$2" >/dev/null 2>&1 ;;
    cask) brew list --cask "$2" >/dev/null 2>&1 ;;
    *)    brew_package_installed "$2" ;;
  esac
}

brew_list_text() {  # item...
  local item out=""
  for item in "$@"; do
    if [[ -n "$out" ]]; then out="$out, $item"; else out="$item"; fi
  done
  printf '%s' "$out"
}

brew_snapshot_versions() {
  local output line
  output=$(brew list --formula --versions 2>/dev/null) || output=""
  while IFS= read -r line; do
    [[ -n "$line" ]] && printf 'formula|%s\n' "$line"
  done <<< "$output"
  output=$(brew list --cask --versions 2>/dev/null) || output=""
  while IFS= read -r line; do
    [[ -n "$line" ]] && printf 'cask|%s\n' "$line"
  done <<< "$output"
}

BREW_UPDATED_PACKAGES=()
brew_collect_updated_packages() {  # before-snapshot after-snapshot
  local before="$1" after="$2" new_line old_line key package seen candidate
  BREW_UPDATED_PACKAGES=()
  while IFS= read -r new_line; do
    [[ -n "$new_line" ]] || continue
    key="${new_line%% *}"
    old_line=""
    while IFS= read -r candidate; do
      if [[ "${candidate%% *}" == "$key" ]]; then old_line="$candidate"; break; fi
    done <<< "$before"
    [[ -n "$old_line" && "$old_line" != "$new_line" ]] || continue
    package="${key#*|}"
    seen=0
    for candidate in ${BREW_UPDATED_PACKAGES[@]+"${BREW_UPDATED_PACKAGES[@]}"}; do
      [[ "$candidate" == "$package" ]] && { seen=1; break; }
    done
    ((seen)) || BREW_UPDATED_PACKAGES+=("$package")
  done <<< "$after"
}

do_brew_update() {
  if ! have brew; then
    skip "brew update" "Homebrew not installed"
    return
  fi
  run "brew update" brew update --verbose
  run "brew outdated" brew outdated --verbose
}

do_brew_upgrade() {
  if ! have brew; then
    skip "brew upgrade" "Homebrew not installed"
    return
  fi

  local before_versions after_versions updated_text upgrade_status
  if ((DRY_RUN)); then
    HOMEBREW_NO_INSTALL_CLEANUP=1 \
      run_no_summary "brew upgrade" brew upgrade --formula --yes --verbose
    RESULTS+=("${YELLOW}➜${RESET} ${CURRENT_COLOR}brew upgrade${RESET} ${DIM}(dry-run)${RESET}")
    return
  fi

  before_versions=$(brew_snapshot_versions)
  HOMEBREW_NO_INSTALL_CLEANUP=1 \
    run_no_summary "brew upgrade" brew upgrade --formula --yes --verbose
  upgrade_status=$LAST_RUN_STATUS
  after_versions=$(brew_snapshot_versions)
  brew_collect_updated_packages "$before_versions" "$after_versions"
  updated_text=$(brew_list_text ${BREW_UPDATED_PACKAGES[@]+"${BREW_UPDATED_PACKAGES[@]}"})
  [[ -n "$updated_text" ]] || updated_text="none"
  if ((upgrade_status == 0)); then
    RESULTS+=("${GREEN}✓${RESET} ${CURRENT_COLOR}brew upgraded: ${updated_text}${RESET}")
  else
    RESULTS+=("${RED}✗${RESET} ${CURRENT_COLOR}brew upgrade failed; updated before failure: ${updated_text}${RESET}")
  fi
}

do_brew_casks() {
  if ! have brew; then
    skip "brew casks" "Homebrew not installed"
    return
  fi
  HOMEBREW_NO_INSTALL_CLEANUP=1 \
    run "brew casks" brew upgrade --cask --yes --no-quit --verbose
}

do_brew_cleanup() {
  if ! have brew; then
    skip "brew cleanup" "Homebrew not installed"
    return
  fi
  run "brew cleanup --prune" brew cleanup --prune=all
}

do_brew_doctor() {
  if ! have brew; then
    skip "brew doctor" "Homebrew not installed"
    return
  fi
  run "brew doctor" brew doctor
}

do_android() {
  if have android; then
    run "android update" android update
    # `android sdk update` with no package name updates every installed SDK
    # package (platform-tools, build-tools, platforms, emulator, …) to latest.
    run "android sdk update" android sdk update
  else
    skip "android" "not installed"
  fi
}

do_android_skills() {
  if ! skills_cli; then
    skip "android skills" "skills.sh CLI unavailable (needs npx or a global 'skills')"
    return
  fi

  resolve_skills ${ENABLED_GROUPS[@]+"${ENABLED_GROUPS[@]}"} -- \
    ${EXTRA_SKILLS[@]+"${EXTRA_SKILLS[@]}"} || { skip "android skills" "unknown group in ENABLED_GROUPS"; return; }

  if ((${#RESOLVED_ANDROID_SKILLS[@]} == 0)); then
    skip "android skills" "no android skills in enabled groups"
    return
  fi

  skills_agents "${SKILL_TARGETS[@]}"
  if ((${#SKILLS_AGENTS[@]} == 0)); then
    skip "android skills" "no targets in SKILL_TARGETS"
    return
  fi

  # `android:NAME` entries are skills in the android/skills repo, selected by
  # name — one clone covers all of them.
  run "skills add $ANDROID_SKILLS_REPO (${#RESOLVED_ANDROID_SKILLS[@]})" \
    "${SKILLS_CMD[@]}" add "$ANDROID_SKILLS_REPO" \
    -s "${RESOLVED_ANDROID_SKILLS[@]}" -a "${SKILLS_AGENTS[@]}" -g -y
}

do_flutter() {
  if have flutter; then
    run "flutter upgrade --force" flutter upgrade --force
  else
    skip "flutter" "not installed"
  fi
}

do_sdk() {
  local init="$HOME/.sdkman/bin/sdkman-init.sh"
  if [[ ! -s "$init" ]]; then
    skip "sdk" "SDKMAN not installed"
    return
  fi

  # `sdk` is a shell function provided by SDKMAN's init script, not a binary,
  # so source it before use (the `have` check wouldn't find it otherwise).
  # SDKMAN's init and subcommand scripts reference unset vars (e.g.
  # $ZSH_VERSION), which abort under `set -u`. Relax nounset for the whole
  # SDKMAN section and restore it before returning.
  set +u
  # shellcheck disable=SC1090
  source "$init"
  if ! declare -F sdk >/dev/null; then
    set -u
    skip "sdk" "SDKMAN init did not provide the sdk function"
    return
  fi

  # SDKMAN re-sources etc/config (sdkman_auto_answer=false) on every `sdk`
  # call, so an env override won't stick. Feed `yes` on stdin instead so any
  # confirmation prompt is auto-accepted and the step runs unattended.
  sdk_auto() { yes 2>/dev/null | sdk "$@"; }

  run "sdk selfupdate"              sdk_auto selfupdate          # update SDKMAN itself
  run "sdk update"                  sdk_auto update              # refresh candidate metadata
  run "sdk upgrade"                 sdk_auto upgrade             # upgrade all installed candidates
  run "sdk install kotlintoolchain" sdk_auto install kotlintoolchain
  # kotlintoolchain is a "hidden" candidate (absent from `sdk list candidates`),
  # so the no-arg `sdk upgrade` above doesn't reliably cover it — upgrade it
  # explicitly. No-op ("up-to-date") when already on the latest version.
  run "sdk upgrade kotlintoolchain"  sdk_auto upgrade kotlintoolchain

  # Warm up the Kotlin toolchain. The `kotlintoolchain` candidate only installs
  # a thin `kotlin` launcher; the real toolchain (CLI dist + JRE) is downloaded
  # lazily on the first `kotlin` invocation. Trigger that download now via
  # `kotlin --version` so the user's first real use isn't blocked on it.
  # No-op (prints the version from cache) once the toolchain is already present.
  if have kotlin; then
    run "kotlin toolchain warm-up" kotlin --version
  else
    skip "kotlin toolchain warm-up" "kotlin not on PATH"
  fi

  set -u
}

do_rust() {
  if have rustup; then
    run "rustup update" rustup update
  else
    skip "rustup" "not installed"
  fi
}

do_pipx() {
  if have pipx; then
    run "pipx upgrade-all" pipx upgrade-all
  else
    skip "pipx" "not installed"
  fi
}

do_gh_ext() {
  if have gh; then
    run "gh extension upgrade --all" gh extension upgrade --all
  else
    skip "gh" "not installed"
  fi
}

do_skills() {
  if ! skills_cli; then
    skip "skill" "skills.sh CLI unavailable (needs npx or a global 'skills')"
    return
  fi

  resolve_skills ${ENABLED_GROUPS[@]+"${ENABLED_GROUPS[@]}"} -- \
    ${EXTRA_SKILLS[@]+"${EXTRA_SKILLS[@]}"} || { skip "skill" "unknown group in ENABLED_GROUPS"; return; }

  if ((${#RESOLVED_GH_SKILLS[@]} == 0)); then
    skip "skill" "no gh skills in enabled groups"
    return
  fi

  skills_agents "${SKILL_TARGETS[@]}"
  if ((${#SKILLS_AGENTS[@]} == 0)); then
    skip "skill install" "no targets in SKILL_TARGETS"
    return
  fi

  # Install one repo at a time so skills.sh clones each source once; it selects
  # the wanted skills within by name (SKILL_NAMES) and places them into every
  # agent in SKILLS_AGENTS (-g installs at user/global scope).
  local repo
  gh_skill_repos
  for repo in "${SKILL_REPOS[@]}"; do
    gh_skill_names "$repo"
    run "skills add $repo (${#SKILL_NAMES[@]})" \
      "${SKILLS_CMD[@]}" add "$repo" \
      -s "${SKILL_NAMES[@]}" -a "${SKILLS_AGENTS[@]}" -g -y
  done
}

# ---------- project-local skills ----------

# Walks up from a directory looking for a .manul.conf; prints the project root.
find_project_root() {  # [start-dir]
  local dir="${1:-$PWD}"
  while :; do
    if [[ -f "$dir/$PROJECT_CONF_NAME" ]]; then echo "$dir"; return 0; fi
    [[ "$dir" == "$HOME" || "$dir" == "/" ]] && return 1
    dir=$(dirname "$dir")
  done
}

registry_has() { grep -qsxF -- "$1" "$REGISTRY_FILE" 2>/dev/null; }

registry_add() {  # abs-path
  registry_has "$1" && return 0
  mkdir -p "$MANUL_CONFIG_DIR"
  printf '%s\n' "$1" >> "$REGISTRY_FILE"
}

registry_remove() {  # abs-path; returns 1 if the path was not registered
  registry_has "$1" || return 1
  local tmp
  tmp=$(mktemp) || return 1
  grep -vxF -- "$1" "$REGISTRY_FILE" > "$tmp"
  mv "$tmp" "$REGISTRY_FILE"
}

# Prints registered project paths, skipping comments, blanks, and (with a
# warning) directories that no longer exist. Output is consumed by
# do_projects, so it must stay machine-clean — annotated human output lives
# in 'project list'.
registry_list() {
  [[ -f "$REGISTRY_FILE" ]] || return 0
  local line
  while IFS= read -r line || [[ -n "$line" ]]; do
    [[ -z "$line" || "$line" == \#* ]] && continue
    if [[ -d "$line" ]]; then
      echo "$line"
    else
      echo "warning: registered project no longer exists: $line (run '$(basename "$0") project prune')" >&2
    fi
  done < "$REGISTRY_FILE"
}

# Validates that a .manul.conf contains nothing but blank lines, comments,
# and literal assignments (= or +=) to SKILL_GROUPS / EXTRA_SKILLS / TARGETS.
# Values must be literal words or quoted strings — no command substitution,
# variable expansion, or any other command syntax — because the file is
# sourced (i.e. executed) afterwards and may come from an untrusted repo.
# Rejects the whole file on the first offending line and returns 1.
validate_project_config() {  # conf-file
  local conf="$1" line lineno=0
  local sq="'[^']*'"                       # single-quoted literal
  local dq='"[^"$`\]*"'                    # double-quoted literal, no $ ` \
  local word='[A-Za-z0-9_.:/@%+-]+'        # bare-word literal
  local elem="($word|$dq|$sq)"
  local blank_re='^[[:space:]]*(#.*)?$'
  local assign_re="^[[:space:]]*(SKILL_GROUPS|EXTRA_SKILLS|TARGETS)\+?=(\(([[:space:]]*$elem)*[[:space:]]*\)|$elem?)[[:space:]]*(#.*)?$"
  while IFS= read -r line || [[ -n "$line" ]]; do
    lineno=$((lineno + 1))
    [[ "$line" =~ $blank_re ]] && continue
    [[ "$line" =~ $assign_re ]] && continue
    {
      echo "warning: REFUSING to load $conf"
      echo "         line $lineno is not a literal SKILL_GROUPS/EXTRA_SKILLS/TARGETS assignment:"
      echo "         $line"
      echo "         (the file is executed as bash, so anything else could run arbitrary code)"
    } >&2
    return 1
  done < "$conf"
  return 0
}

# Reads a project's .manul.conf into PROJ_GROUPS / PROJ_SKILLS / PROJ_TARGETS.
# The file is validated first (literal assignments only, see
# validate_project_config) and skipped entirely if anything else is found;
# only then is it sourced, in a subshell so it cannot alter global state.
# Only the variables SKILL_GROUPS, EXTRA_SKILLS, and TARGETS are honored.
# (Not GROUPS — bash silently ignores assignments to that special variable.)
load_project_config() {  # project_root
  local conf="$1/$PROJECT_CONF_NAME"
  PROJ_GROUPS=()
  PROJ_SKILLS=()
  PROJ_TARGETS=(${DEFAULT_PROJECT_TARGETS[@]+"${DEFAULT_PROJECT_TARGETS[@]}"})
  [[ -f "$conf" ]] || return 1
  validate_project_config "$conf" || return 1
  local out
  out=$(
    SKILL_GROUPS=(); EXTRA_SKILLS=(); TARGETS=()
    # shellcheck disable=SC1090
    source "$conf" >/dev/null 2>&1 || exit 1
    for x in ${SKILL_GROUPS[@]+"${SKILL_GROUPS[@]}"}; do printf 'G|%s\n' "$x"; done
    for x in ${EXTRA_SKILLS[@]+"${EXTRA_SKILLS[@]}"}; do printf 'S|%s\n' "$x"; done
    for x in ${TARGETS[@]+"${TARGETS[@]}"}; do printf 'T|%s\n' "$x"; done
  ) || return 1
  local line had_targets=0
  while IFS= read -r line; do
    case "$line" in
      "G|"*) PROJ_GROUPS+=("${line#G|}") ;;
      "S|"*) PROJ_SKILLS+=("${line#S|}") ;;
      "T|"*)
        ((had_targets)) || { PROJ_TARGETS=(); had_targets=1; }
        PROJ_TARGETS+=("${line#T|}") ;;
    esac
  done <<< "$out"
  return 0
}

# Refreshes one project's local skills from its .manul.conf: resolves the
# configured skill groups/extras and installs the gh/android skills into the
# project. Shared by do_projects (all registered projects) and
# 'project refresh' (a single project). Returns 1 when the project config
# cannot be read or references an unknown skill group.
refresh_project() {  # project_root
  local root="$1" proj_label repo
  proj_label=$(basename "$root")
  if ! load_project_config "$root"; then
    skip "project $proj_label" "failed to read $PROJECT_CONF_NAME"
    return 1
  fi
  if ! resolve_skills ${PROJ_GROUPS[@]+"${PROJ_GROUPS[@]}"} -- \
      ${PROJ_SKILLS[@]+"${PROJ_SKILLS[@]}"}; then
    skip "project $proj_label" "unknown skill group in $PROJECT_CONF_NAME"
    return 1
  fi

  if ((${#RESOLVED_GH_SKILLS[@]} == 0 && ${#RESOLVED_ANDROID_SKILLS[@]} == 0)); then
    return 0
  fi

  if ! skills_cli; then
    skip "project $proj_label" "skills.sh CLI unavailable (needs npx or a global 'skills')"
    return 1
  fi

  skills_agents ${PROJ_TARGETS[@]+"${PROJ_TARGETS[@]}"}
  if ((${#SKILLS_AGENTS[@]} == 0)); then
    skip "project $proj_label" "no targets in $PROJECT_CONF_NAME"
    return 1
  fi

  # Install at project scope: skills.sh uses the CWD, so run inside $root.
  gh_skill_repos
  for repo in ${SKILL_REPOS[@]+"${SKILL_REPOS[@]}"}; do
    gh_skill_names "$repo"
    run "skills add $repo → $proj_label" \
      skills_add_in "$root" "$repo" \
      -s "${SKILL_NAMES[@]}" -a "${SKILLS_AGENTS[@]}" -y
  done

  if ((${#RESOLVED_ANDROID_SKILLS[@]})); then
    run "skills add $ANDROID_SKILLS_REPO → $proj_label" \
      skills_add_in "$root" "$ANDROID_SKILLS_REPO" \
      -s "${RESOLVED_ANDROID_SKILLS[@]}" -a "${SKILLS_AGENTS[@]}" -y
  fi
}

do_projects() {
  local projects=() root
  while IFS= read -r root; do projects+=("$root"); done < <(registry_list)

  if ((${#projects[@]} == 0)); then
    skip "project skills" "no registered projects (see 'project add')"
    return
  fi

  for root in "${projects[@]}"; do
    # A bad config skips that project (refresh_project prints why) but must
    # not fail the whole step, matching the old inner-loop 'continue'.
    refresh_project "$root" || true
  done
}

# Syncs the custom Claude Code subagents into ~/.claude/agents/ from the
# agent-tools repo, where agents/<name>.agent.md is the source of truth. Each
# agent installs as <name>.md (Claude Code's expected extension). Mirrors
# do_claude_md: fetch to a temp file first so a failed download never clobbers
# an existing agent file. Uses 'gh' for authenticated (private-repo) access.
do_agents() {
  if ! have gh; then
    skip "custom agents" "gh (GitHub CLI) not installed"
    return
  fi

  local dest_dir="$HOME/.claude/agents"
  mkdir -p "$dest_dir"

  sync_agent() {  # agent-name
    local name="$1" tmp
    tmp=$(mktemp) || return 1
    if gh api "repos/${SOURCE_REPO}/contents/${AGENTS_PATH}/${name}.agent.md" \
         --jq '.content' | base64 -d > "$tmp" 2>/dev/null && [[ -s "$tmp" ]]; then
      mv "$tmp" "$dest_dir/${name}.md"
    else
      rm -f "$tmp"
      return 1
    fi
  }

  local name
  for name in "${AGENTS[@]}"; do
    run "agent ${name} → ${name}.md" sync_agent "$name"
  done
}

# Syncs the global Claude instruction file (~/.claude/CLAUDE.md) from the
# agent-tools repo, where instructions/CLAUDE.md is the source of truth.
# Uses 'gh' for authenticated access (works with private repos).
# Downloads to a temp file first so a failed fetch never truncates the
# existing global file.
do_claude_md() {
  if ! have gh; then
    skip "global CLAUDE.md" "gh (GitHub CLI) not installed"
    return
  fi

  local dest="$HOME/.claude/CLAUDE.md"

  sync_claude_md() {
    local tmp
    tmp=$(mktemp) || return 1
    if gh api "repos/${SOURCE_REPO}/contents/${CLAUDE_MD_PATH}" \
         --jq '.content' | base64 -d > "$tmp" 2>/dev/null && [[ -s "$tmp" ]]; then
      mkdir -p "$(dirname "$dest")"
      mv "$tmp" "$dest"
    else
      rm -f "$tmp"
      return 1
    fi
  }

  run "global CLAUDE.md → $dest" sync_claude_md
}

# ---------- cleanup / maintenance steps ----------
do_cleanup() {
  cleanup_skip() {
    skip "$1" "$2" "no_summary"
  }

  # Per-tool cache-clean commands. Format: "RUN_LABEL|SKIP_LABEL|REASON|CMD"
  # — CMD is a space-separated command line, run (labelled RUN_LABEL) when
  # its first word is installed; otherwise the step is skipped as SKIP_LABEL
  # with REASON.
  local -a cleanup_cmds=(
    "npm cache clean|npm cache clean|npm not installed|npm cache clean --force"
    "pnpm store prune|pnpm store prune|pnpm not installed|pnpm store prune"
    "yarn cache clean|yarn cache clean|yarn not installed|yarn cache clean"
    "poetry cache clear|poetry cache clear|poetry not installed|poetry cache clear --all"
    "gem cleanup|gem cleanup|gem not installed|gem cleanup"
    "dotnet nuget locals all --clear|dotnet cache cleanup|dotnet not installed|dotnet nuget locals all --clear"
    "docker system prune -f|docker system prune|docker not installed|docker system prune -f"
  )

  # Cache directories, rm -rf'ed when present and skipped as SKIP_LABEL with
  # REASON otherwise. Format: "SKIP_LABEL|REASON|PATH" — PATH may end in a
  # glob and must live under $HOME (the run label is shown as ~/…).
  local -a cleanup_dirs=(
    # ~/.deno is the install dir, the cache lives in ~/Library/Caches/deno
    "deno cache cleanup|deno cache not found|$HOME/Library/Caches/deno"
    "bun cache cleanup|bun cache not found|$HOME/.bun/install/cache"
    "playwright cache cleanup|playwright cache not found|$HOME/Library/Caches/ms-playwright"
    "maven cache cleanup|maven cache not found|$HOME/.m2/repository"
    "gradle cache cleanup|gradle cache not found|$HOME/.gradle/caches"
    "cargo cache cleanup|cargo cache not found|$HOME/.cargo/registry/cache"
    "go cache cleanup|go cache not found|$HOME/Library/Caches/go-build"
    "cocoapods cache cleanup|cocoapods not found|$HOME/.cocoapods/repos"
    "xcode derived data cleanup|xcode not found|$HOME/Library/Developer/Xcode/DerivedData"
    # ~/.swiftpm holds configuration/security state, not cache — the cache
    # lives in ~/Library/Caches/org.swift.swiftpm
    "swiftpm cache cleanup|swiftpm cache not found|$HOME/Library/Caches/org.swift.swiftpm"
    "jetbrains cache cleanup|jetbrains cache not found|$HOME/Library/Caches/JetBrains"
    "android studio cache cleanup|android studio not found|$HOME/Library/Caches/Google/AndroidStudio*"
    "bazel cache cleanup|bazel not found|$HOME/.bazel"
    "pants cache cleanup|pants not found|$HOME/.cache/pants"
  )

  local entry run_label label reason cmd path
  for entry in "${cleanup_cmds[@]}"; do
    IFS='|' read -r run_label label reason cmd <<< "$entry"
    if have "${cmd%% *}"; then
      # $cmd is a space-separated command line; word-splitting is intended.
      # shellcheck disable=SC2086
      run "$run_label" $cmd
    else
      cleanup_skip "$label" "$reason"
    fi
  done

  # pip cache cleanup — pip with a pip3 fallback (macOS often ships only
  # pip3), so it doesn't fit the single-command table above.
  if have pip; then
    run "pip cache purge" pip cache purge
  elif have pip3; then
    run "pip3 cache purge" pip3 cache purge
  else
    cleanup_skip "pip cache purge" "pip/pip3 not installed"
  fi

  # Stop gradle daemons before the sweep below removes ~/.gradle/caches
  # (prevents lock issues). pkill also catches wrapper-launched daemons
  # that `gradle --stop` can't see.
  if [[ -d "$HOME/.gradle/caches" ]] && ((! DRY_RUN)); then
    if have gradle; then
      gradle --stop 2>/dev/null || true
    fi
    pkill -f GradleDaemon 2>/dev/null || true
  fi

  for entry in "${cleanup_dirs[@]}"; do
    IFS='|' read -r label reason path <<< "$entry"
    if [[ "$path" == *'*'* ]]; then
      if compgen -G "$path" > /dev/null 2>&1; then
        # Glob path; expansion is intended.
        # shellcheck disable=SC2086
        run "rm -rf ~${path#"$HOME"}" rm -rf $path
      else
        cleanup_skip "$label" "$reason"
      fi
    elif [[ -d "$path" ]]; then
      run "rm -rf ~${path#"$HOME"}" rm -rf "$path"
    else
      cleanup_skip "$label" "$reason"
    fi
  done

  # Library/Caches cleanup
  run "rm -rf ~/Library/Caches/*" rm -rf "$HOME"/Library/Caches/*
}
do_mo_clean() {
  if have mo; then
    run "mo clean" mo clean
  else
    skip "mo" "not installed"
  fi
}

do_mo_optimize() {
  if have mo; then
    run "mo optimize" mo optimize
  else
    skip "mo" "not installed"
  fi
}

do_macos() {
  if have softwareupdate; then
    run "softwareupdate -l" softwareupdate -l
  else
    skip "softwareupdate" "not available"
  fi
}

# ---------- init / bootstrap ----------
# `manul init` installs the full toolchain from scratch, then falls
# through to a normal update run (see RUN_INIT handling below). Every
# installer is idempotent: tools already present are skipped, so re-running
# `init` on a provisioned machine is safe.

# Optional checksum pinning for the staged remote installers (issue #45).
# Users can pin an installer to an expected SHA-256 via pin_sha256 in
# ~/.config/manul/config.toml — entries are "label|sha256", e.g.:
#   pin_sha256 = ["android|<sha>", "gen-ai|<sha>", "sdkman|<sha>", "flutter|<sha>"]
# Empty/unset by default: no pin configured means no behavior change.
# Homebrew's upstream curl|bash one-liner is deliberately left out (it is not
# staged via a temp file, so there is nothing to hash without restructuring).
_verify_sha() {  # label tmp — 0 if unpinned or matching, 1 on mismatch
  local label="$1" tmp="$2" entry expected actual
  for entry in ${MANUL_PIN_SHA256[@]+"${MANUL_PIN_SHA256[@]}"}; do
    [[ "${entry%%|*}" == "$label" ]] || continue
    expected="${entry#*|}"
    actual=$(shasum -a 256 "$tmp" | cut -d' ' -f1)
    [[ "$actual" == "$expected" ]] && return 0
    echo "error: $label installer checksum mismatch (expected $expected, got $actual)" >&2
    return 1
  done
  return 0  # no pin configured for this label — allow
}

# Raw installer commands. Each is wrapped in a function because run() executes
# a command via "$@" (not a shell pipeline), so the curl|bash one-liners and
# env-prefixed invocations need to live inside a function body.
install_homebrew()    { NONINTERACTIVE=1 /bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)"; }
install_android_cli() {
  # Google publishes a per-platform install.sh; it moves the binary into
  # /usr/local/bin (may prompt for sudo on macOS).
  local os arch _tmp
  os=$(uname -s | tr '[:upper:]' '[:lower:]')
  case "$(uname -m)" in
    arm64|aarch64) arch=arm64 ;;
    x86_64|amd64)  arch=x86_64 ;;
    *)             arch=$(uname -m) ;;
  esac
  _tmp=$(mktemp)
  local rc=0
  curl -fsSL "https://dl.google.com/android/cli/latest/${os}_${arch}/install.sh" -o "$_tmp" \
    && _verify_sha android "$_tmp" && bash -n "$_tmp" && bash "$_tmp" || rc=$?
  rm -f "$_tmp"
  return $rc
}
install_gen_ai() {
  local _tmp rc=0
  _tmp=$(mktemp)
  curl -fsSL https://picsart.com/gen-ai-cli/install.sh -o "$_tmp" \
    && _verify_sha gen-ai "$_tmp" && bash -n "$_tmp" && bash "$_tmp" || rc=$?
  rm -f "$_tmp"
  return $rc
}
install_sdkman() {
  local _tmp rc=0
  _tmp=$(mktemp)
  curl -fsSL https://get.sdkman.io -o "$_tmp" \
    && _verify_sha sdkman "$_tmp" && bash -n "$_tmp" && bash "$_tmp" || rc=$?
  rm -f "$_tmp"
  return $rc
}

# Manual Flutter install per https://docs.flutter.dev/install/manual — download
# the official stable zip and extract it (no Homebrew). Picks the right archive
# for the host arch from Flutter's release manifest, and verifies the zip
# against the manifest's sha256 before extracting (the manifest is
# authoritative, so this check is unconditional — issue #62). jq is pulled via
# brew if missing; brew is already present by the time this runs.
install_flutter() {
  local arch json base archive expected actual url tmp
  case "$(uname -m)" in
    arm64|aarch64) arch=arm64 ;;
    *)             arch=x64 ;;
  esac
  have jq || brew install jq >/dev/null 2>&1 || true
  json=$(curl -fsSL https://storage.googleapis.com/flutter_infra_release/releases/releases_macos.json) || return 1
  base=$(printf '%s' "$json" | jq -r '.base_url')
  archive=$(printf '%s' "$json" | jq -r --arg a "$arch" \
    '.current_release.stable as $h | .releases[] | select(.hash==$h and .dart_sdk_arch==$a) | .archive' | head -1)
  expected=$(printf '%s' "$json" | jq -r --arg a "$arch" \
    '.current_release.stable as $h | .releases[] | select(.hash==$h and .dart_sdk_arch==$a) | .sha256' | head -1)
  [[ -n "$base" && -n "$archive" && "$archive" != "null" ]] || return 1
  # Fail closed: a manifest entry without a sha256 means we can't verify.
  if [[ -z "$expected" || "$expected" == "null" ]]; then
    echo "error: Flutter release manifest has no sha256 for $archive" >&2
    return 1
  fi
  url="$base/$archive"
  tmp=$(mktemp -d) || return 1
  if ! curl -fsSL "$url" -o "$tmp/flutter.zip"; then rm -rf "$tmp"; return 1; fi
  actual=$(shasum -a 256 "$tmp/flutter.zip" | cut -d' ' -f1)
  if [[ "$actual" != "$expected" ]]; then
    echo "error: Flutter SDK checksum mismatch (expected $expected, got $actual)" >&2
    rm -rf "$tmp"
    return 1
  fi
  # Honor an optional user pin ("flutter|<sha256>" in pin_sha256) on top of the
  # unconditional manifest check above (issue #63).
  if ! _verify_sha flutter "$tmp/flutter.zip"; then rm -rf "$tmp"; return 1; fi
  mkdir -p "$(dirname "$FLUTTER_DIR")"
  # The zip already contains a top-level flutter/ dir.
  if ! unzip -q "$tmp/flutter.zip" -d "$(dirname "$FLUTTER_DIR")"; then rm -rf "$tmp"; return 1; fi
  rm -rf "$tmp"
}

# Append a line to ~/.zprofile once (idempotent), so a new shell keeps the PATH.
add_to_zprofile() {  # line
  local line="$1" prof="$HOME/.zprofile"
  grep -qsF -- "$line" "$prof" 2>/dev/null && return 0
  printf '%s\n' "$line" >> "$prof"
}

# Printed at the very end of an `init` run: the installers above don't log you
# in, so list the tools that still need interactive authentication.
print_auth_reminder() {
  echo
  hr "$C_INIT"
  printf '%s%s⚠ Manual authentication still required%s\n' "${BOLD}" "$C_INIT" "${RESET}"
  hr "$C_INIT"
  printf '%sThe installers do not sign you in. Authenticate these before first use:%s\n' "${DIM}" "${RESET}"
  printf '  %-14s %s\n' "gh"            "gh auth login"
  printf '  %-14s %s\n' "Claude Code"   "claude  → then /login"
  printf '  %-14s %s\n' "Codex"         "codex  → sign in on first run"
  printf '  %-14s %s\n' "Antigravity"   "agy  → sign in on first run"
  printf '  %-14s %s\n' "Cursor"        "cursor-agent login"
  printf '  %-14s %s\n' "Kiro"          "kiro-cli  → sign in on first run"
  printf '  %-14s %s\n' "Copilot"       "copilot  → GitHub sign-in on first run"
  printf '  %-14s %s\n' "OpenCode"      "opencode auth login"
  printf '  %-14s %s\n' "Kilo"          "kilo  → sign in on first run"
  printf '  %-14s %s\n' "Picsart gen-ai" "gen-ai login"
  printf '  %-14s %s\n' "context7"      "ctx7  → set your Context7 API key if prompted"
}

# Install $cmd via $installer only if missing; record via run()/skip().
ensure_cmd() {  # cmd label installer-cmd [args...]
  local cmd="$1" label="$2"; shift 2
  if have "$cmd"; then
    skip "install $label" "already installed"
  else
    run "install $label" "$@"
    hash -r 2>/dev/null
  fi
}

ensure_brew_formula() {  # cmd formula
  local cmd="$1" formula="$2"
  if ! have brew; then skip "install $formula" "brew not available"; return; fi
  if have "$cmd"; then skip "install $formula" "already installed"; return; fi
  run "brew install $formula" brew install "$formula"
  hash -r 2>/dev/null
}

ensure_brew_cask() {  # cmd cask
  local cmd="$1" cask="$2"
  if ! have brew; then skip "install $cask" "brew not available"; return; fi
  if have "$cmd"; then skip "install $cask" "already installed"; return; fi
  run "brew install --cask $cask" brew install --cask "$cask"
  hash -r 2>/dev/null
}

do_init() {
  # Prepend the dirs installers drop binaries into so the `have` checks below
  # (and the trailing manul run) can see them this session.
  export PATH="$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:$FLUTTER_DIR/bin:$PATH"

  # 0. Xcode Command Line Tools — provides git + compilers and is a hard
  #    prerequisite for Homebrew, so install it first. `xcode-select --install`
  #    opens a GUI dialog and returns immediately; the rest proceeds once done.
  if xcode-select -p >/dev/null 2>&1; then
    skip "install Xcode Command Line Tools" "already installed"
  else
    run "install Xcode Command Line Tools" xcode-select --install
  fi

  # 1. Homebrew — base package manager for most tools below.
  ensure_cmd brew "Homebrew" install_homebrew
  # Load brew into this shell so the formula/cask installs can run.
  if have brew; then
    eval "$(brew shellenv)"
  elif [[ -x /opt/homebrew/bin/brew ]]; then
    eval "$(/opt/homebrew/bin/brew shellenv)"
  elif [[ -x /usr/local/bin/brew ]]; then
    eval "$(/usr/local/bin/brew shellenv)"
  fi
  hash -r 2>/dev/null

  # 2. Android CLI, then initialize its environment (skills etc).
  ensure_cmd android "Android CLI" install_android_cli
  if have android; then
    run "android init" android init
  else
    skip "android init" "android not installed"
  fi

  # 2b. Android SDK — use the android CLI's own package manager to pull the core
  #     SDK components: platform-tools (adb/fastboot), the emulator, a recent
  #     platform, and matching build-tools. `android sdk install` defaults each
  #     package to its latest version and is idempotent (already-installed
  #     packages are no-ops), so re-running is safe. Bump the API level here when
  #     a newer stable platform is needed.
  if have android; then
    run "android sdk install (${ANDROID_SDK_PACKAGES[*]})" \
      android sdk install "${ANDROID_SDK_PACKAGES[@]}"
  else
    skip "android sdk install" "android not installed"
  fi

  # 3. Tooling via Homebrew, driven by the INIT_BREW_FORMULAS / INIT_BREW_CASKS
  #    config lists ("CMD|PACKAGE" — install PACKAGE when CMD is missing).
  local entry cmd pkg
  for entry in ${INIT_BREW_FORMULAS[@]+"${INIT_BREW_FORMULAS[@]}"}; do
    IFS='|' read -r cmd pkg <<< "$entry"
    ensure_brew_formula "$cmd" "$pkg"
  done

  # git — always install Homebrew's git, even though the Command Line Tools
  # already provide one. Keyed on brew's own install state (not `have git`,
  # which the CLT git satisfies); brew is earlier in PATH via `brew shellenv`,
  # so its git takes precedence over /usr/bin/git once installed.
  if ! have brew; then
    skip "install git" "brew not available"
  elif brew list --formula git >/dev/null 2>&1; then
    skip "brew install git" "already installed"
  else
    run "brew install git" brew install git
    hash -r 2>/dev/null
  fi

  # 4. Agent CLI casks (delegation fleet from CLAUDE.md), same config-driven
  #    "CMD|PACKAGE" scheme as the formulas above.
  for entry in ${INIT_BREW_CASKS[@]+"${INIT_BREW_CASKS[@]}"}; do
    IFS='|' read -r cmd pkg <<< "$entry"
    ensure_brew_cask "$cmd" "$pkg"
  done

  # 4a. User-managed Homebrew taps, formulae, and casks.
  if ((${#BREW_TAPS[@]} + ${#BREW_BREWS[@]} + ${#BREW_CASKS[@]} + ${#BREW_PACKAGES[@]})); then
    install_configured_brew_packages
  fi

  # 4b. Wire rtk into each installed agent, driven by RTK_AGENTS
  #     ("LABEL|CMD|RTK_INIT_ARGS"). `rtk init` writes the agent's
  #     RTK.md/instructions and patches its hook config; it's idempotent
  #     (re-runs report "already up to date").
  local label args
  if have rtk; then
    for entry in ${RTK_AGENTS[@]+"${RTK_AGENTS[@]}"}; do
      IFS='|' read -r label cmd args <<< "$entry"
      if have "$cmd"; then
        # $args is a space-separated flag list; word-splitting is intended.
        # shellcheck disable=SC2086
        run "rtk init → $label" rtk init $args
      else
        skip "rtk init → $label" "$cmd not installed"
      fi
    done
  else
    skip "rtk init (agent hooks)" "rtk not installed"
  fi

  # 5. Extra CLIs.
  ensure_cmd gen-ai "Picsart gen-ai CLI" install_gen_ai
  # skills.sh — backs the `skills`/`android-skills` steps (agent skill sync).
  if have npm; then
    ensure_cmd skills "skills.sh CLI" npm install -g skills@latest
  else
    skip "install skills.sh CLI" "npm not installed"
  fi
  if have npm; then
    ensure_cmd ctx7 "context7 CLI (ctx7)" npm install -g ctx7@latest
  else
    skip "install context7 CLI (ctx7)" "npm not installed"
  fi
  # playwright-cli — backs the repo's playwright-cli skill (browser automation).
  # Browsers download lazily on first use; note that the trailing cleanup step
  # wipes ~/Library/Caches/ms-playwright via the blanket ~/Library/Caches/* rm,
  # so don't warm them up here (they'd be deleted immediately).
  if have npm; then
    ensure_cmd playwright-cli "Playwright CLI" npm install -g @playwright/cli@latest
  else
    skip "install Playwright CLI" "npm not installed"
  fi
  # markitdown — required by the repo's own markitdown skill (a pipx package).
  if have pipx; then
    ensure_cmd markitdown "markitdown[all]" pipx install 'markitdown[all]'
  else
    skip "install markitdown[all]" "pipx not installed"
  fi

  # 6. Flutter SDK — manual install (downloaded zip, not Homebrew). Add its bin
  #    to PATH for this session and persist it in ~/.zprofile.
  ensure_cmd flutter "Flutter SDK (manual)" install_flutter
  if [[ -x "$FLUTTER_DIR/bin/flutter" ]]; then
    export PATH="$FLUTTER_DIR/bin:$PATH"
    add_to_zprofile "export PATH=\"$FLUTTER_DIR/bin:\$PATH\""
    hash -r 2>/dev/null
  fi

  # 7. SDKMAN provides `sdk`; the trailing manul `sdk` step then runs
  #    `sdk install kotlintoolchain`, so the Kotlin toolchain lands there.
  if [[ -s "$HOME/.sdkman/bin/sdkman-init.sh" ]]; then
    skip "install SDKMAN" "already installed"
  else
    run "install SDKMAN" install_sdkman
  fi
}

# ---------- argument parsing ----------

usage() {
  cat <<EOF
${BOLD}Usage:${RESET} $(basename "$0") [options] [step-id ...]

Runs dev-tool update steps in order. Without arguments every step runs
except those in SKIP_STEPS (by default: brew-casks, brew-cleanup,
brew-doctor, and cleanup). Run an opt-in step explicitly when you want it.
Failures in one step do not abort the rest.

${BOLD}Options:${RESET}
  -h, --help            Show this help and exit
  -V, --version         Print version and exit
  -n, --dry-run         Print effectful commands instead of executing them
  -l, --list            List available step IDs and exit
  -o, --only IDS        Comma-separated list of step IDs to run
                        (may be passed multiple times; combines with positional IDs)
  -s, --skip IDS        Comma-separated list of step IDs to skip
                        (may be passed multiple times; applied after --only)

Positional arguments are treated as extra --only entries.
The deprecated 'brew' alias selects brew-update, brew-upgrade, brew-casks,
and brew-cleanup. Use the individual IDs for new scripts and configuration.

${BOLD}Subcommands:${RESET}
  init                  Install the full toolchain from scratch, then run a
                        normal update. Installs (idempotently): Xcode Command
                        Line Tools, Homebrew, git, the INIT_BREW_FORMULAS and
                        INIT_BREW_CASKS package lists plus the taps, brews,
                        and casks configured in [brew]
                        (node, pipx, uv, gh, mo, the agent CLIs, rtk), wires
                        rtk hooks (RTK_AGENTS),
                        Android CLI + 'android init' + Android SDK
                        (ANDROID_SDK_PACKAGES), gen-ai, skills.sh, ctx7,
                        playwright-cli,
                        markitdown, Flutter (manual), and SDKMAN
                        (kotlintoolchain lands via the trailing sdk step).
                        Prints an auth reminder for tools that need a login.
  project add [PATH]    Register a project (needs $PROJECT_CONF_NAME) so the
                        'projects' step refreshes its local skills
  project remove [PATH] Unregister a project
  project list          List registered projects
  project init [PATH]   Create a $PROJECT_CONF_NAME template and register the project
  project refresh [PATH]
                        Refresh one project's skills (defaults to the project
                        containing the current directory)
  brew install PACKAGE  Install a formula or cask and add it to the typed
                        [brew] list
  brew uninstall PACKAGE
                        Uninstall a formula or cask and remove it from the config
  config                Create the user config from a template if missing, then
                        open it in \$EDITOR ('config --path' prints its location)

${BOLD}Configuration:${RESET}
  Repo-local config: config.local.toml (loaded before user config)
  User config:        $USER_CONFIG
  Project config:     <project>/$PROJECT_CONF_NAME
  Skill groups:       ${GROUP_IDS[*]}

${BOLD}Available steps:${RESET}
$(for entry in "${STEPS[@]}"; do
    IFS='|' read -r id color title <<< "$entry"
    printf '  %-12s %s\n' "$id" "$title"
  done)

${BOLD}Examples:${RESET}
  # Bootstrap a brand-new machine, then update everything
  $(basename "$0") init

  # Run every step
  $(basename "$0")

  # Refresh Homebrew metadata, upgrade formulae, then update Flutter
  $(basename "$0") brew-update brew-upgrade flutter
  $(basename "$0") --only brew-update,brew-upgrade,flutter

  # Opt in to safe Homebrew cask upgrades
  $(basename "$0") brew-casks

  # Run Homebrew diagnostics separately
  $(basename "$0") brew-doctor

  # Everything except the skills step and macOS check
  $(basename "$0") --skip skills,macos

  # Only the skills step
  $(basename "$0") -o skills

  # Set up per-project skills, then refresh them
  cd ~/Projects/myapp && $(basename "$0") project init
  $(basename "$0") --only projects
EOF
}

list_steps() {
  local entry id color title mark x
  for entry in "${STEPS[@]}"; do
    IFS='|' read -r id color title <<< "$entry"
    mark=""
    for x in ${SKIP_STEPS[@]+"${SKIP_STEPS[@]}"}; do
      [[ "$x" == "$id" ]] && mark=" ${YELLOW}(skipped by config)${RESET}"
    done
    printf '%-12s  %s%s\n' "$id" "$title" "$mark"
  done
}

# ---------- config / project subcommands ----------

write_user_config_template() {  # dest
  cat > "$1" <<'EOF'
# manul user config (TOML) — loaded after the built-in defaults; assignments
# here replace the default value. Supported syntax: key = "string",
# key = ["item", ...] (multi-line OK), # comments, and the [brew],
# [skill_groups] / [skill_groups_extra] tables. Only configuration belongs
# here; step order and step implementations live in the script.
# Top-level keys: skill_targets, enabled_groups, extra_skills, agents,
# skip_steps, android_sdk_packages, flutter_dir, source_repo, agents_path,
# claude_md_path, manul_repo, manul_install_path, init_brew_formulas,
# init_brew_casks, rtk_agents, pin_sha256.

# Only install these skill groups globally (default: all groups):
#enabled_groups = ["base", "kmp", "android", "flutter"]

# Skip steps by default (--only <step> still runs them explicitly).
# Built-in default is ["brew-casks", "brew-cleanup", "brew-doctor", "cleanup"];
# assigning here replaces it:
#skip_steps = ["brew-casks", "brew-cleanup", "brew-doctor", "macos", "cleanup"]

# Add one-off skills outside any group ("gh:REPO|PATH" or "android:NAME"):
#extra_skills = ["gh:owner/repo|skills/my-skill"]

# Pin init installers to an expected SHA-256 ("label|sha256");
# labels: android, gen-ai, sdkman, flutter:
#pin_sha256 = ["sdkman|<sha256>", "flutter|<sha256>"]

# Keep these Homebrew taps, formulae, and casks installed:
#[brew]
#taps = ["tw93/tap"]
#brews = ["jq", "ffmpeg", "tw93/tap/mole"]
#casks = ["visual-studio-code", "docker"]

# Override a built-in group, or define a custom one (new group names are
# registered automatically, so --help lists them):
#[skill_groups]
#web = ["gh:owner/repo|skills/react-skill"]

# Extend an existing group instead of replacing it:
#[skill_groups_extra]
#base = ["gh:owner/repo|skills/another-skill"]
EOF
}

write_project_conf_template() {  # dest
  cat > "$1" <<'EOF'
# .manul.conf — per-project skill config for manul (safe to commit).
# `manul --only projects` (or a plain `manul` run) installs/updates the
# resolved skills into this project. Only these three variables are read:

# Skill groups this project needs (see `manul --help` for the group list):
SKILL_GROUPS=()

# Extra one-off skills ("gh:REPO|PATH" or "android:NAME"):
#EXTRA_SKILLS=("gh:owner/repo|skills/my-skill")

# Where to install inside the project (applies to gh: skills only;
# android: skills always install via --agent=claude-code --project=<root>):
#   claude-code → .claude/skills    agents → .agents/skills
#TARGETS=(claude-code agents)
EOF
}

cmd_config() {
  if [[ "${1:-}" == "--path" ]]; then
    echo "$USER_CONFIG"
    return 0
  fi
  if [[ ! -f "$USER_CONFIG" ]]; then
    mkdir -p "$MANUL_CONFIG_DIR"
    write_user_config_template "$USER_CONFIG"
    echo "created: $USER_CONFIG"
  fi
  "${EDITOR:-vi}" "$USER_CONFIG"
}

valid_brew_package() {  # package
  [[ "$1" =~ ^[A-Za-z0-9][A-Za-z0-9@+._/-]*$ ]]
}

print_brew_list() {  # key item...
  local key="$1" item
  shift
  printf '%s = [\n' "$key"
  for item in "$@"; do
    printf '  "%s",\n' "$item"
  done
  echo "]"
}

brew_config_has() {  # package
  local item
  for item in \
    ${BREW_BREWS[@]+"${BREW_BREWS[@]}"} \
    ${BREW_CASKS[@]+"${BREW_CASKS[@]}"} \
    ${BREW_PACKAGES[@]+"${BREW_PACKAGES[@]}"}; do
    [[ "$item" == "$1" ]] && return 0
  done
  return 1
}

brew_config_add_typed() {  # brew|cask package
  local kind="$1" package="$2"
  brew_config_has "$package" && return 1
  if [[ "$kind" == "cask" ]]; then
    BREW_CASKS+=("$package")
  else
    BREW_BREWS+=("$package")
  fi
  return 0
}

# Classify entries from the former unified `packages` key before writing the
# new typed shape. Installed casks are detectable; every other legacy entry is
# conservatively treated as a formula.
normalize_legacy_brew_packages() {
  local package legacy=()
  legacy=(${BREW_PACKAGES[@]+"${BREW_PACKAGES[@]}"})
  BREW_PACKAGES=()
  for package in ${legacy[@]+"${legacy[@]}"}; do
    if brew list --cask "$package" >/dev/null 2>&1; then
      brew_config_add_typed cask "$package" || true
    else
      brew_config_add_typed brew "$package" || true
    fi
  done
}

# Atomically relocates [brew] to the end and rewrites its typed lists. Keeping
# the table last prevents later root keys from accidentally becoming brew keys.
# The former unified packages key and formulas alias are removed.
save_brew_packages() {
  mkdir -p "$MANUL_CONFIG_DIR"
  if [[ ! -f "$USER_CONFIG" ]]; then
    write_user_config_template "$USER_CONFIG" || return 1
  fi

  local tmp line section="" in_brew=0 skipping=0 key rhs
  local re_section='^[[:space:]]*\[([A-Za-z0-9_-]+)\][[:space:]]*$'
  local re_brew_key='^[[:space:]]*(packages|taps|brews|formulas|casks)[[:space:]]*=[[:space:]]*(.*)$'
  local re_any_key='^[[:space:]]*([A-Za-z0-9_-]+)[[:space:]]*='
  normalize_legacy_brew_packages
  tmp=$(mktemp "$MANUL_CONFIG_DIR/config.toml.tmp.XXXXXX") || return 1

  while IFS= read -r line || [[ -n "$line" ]]; do
    if ((skipping)); then
      [[ "$line" == *"]"* ]] && skipping=0
      continue
    fi
    if [[ "$line" =~ $re_section ]]; then
      section="${BASH_REMATCH[1]}"
      if [[ "$section" == "brew" ]]; then
        in_brew=1
        continue
      fi
      in_brew=0
      printf '%s\n' "$line" >> "$tmp"
      continue
    fi
    if ((in_brew)) && [[ "$line" =~ $re_brew_key ]]; then
      rhs="${BASH_REMATCH[2]}"
      [[ "$rhs" == *"]"* ]] || skipping=1
      continue
    fi
    if ((in_brew)) && [[ "$line" =~ $re_any_key ]]; then
      key="${BASH_REMATCH[1]}"
      if _toml_is_top_level_key "$key"; then
        in_brew=0
      fi
    fi
    printf '%s\n' "$line" >> "$tmp"
  done < "$USER_CONFIG"

  {
    printf '\n[brew]\n'
    print_brew_list taps ${BREW_TAPS[@]+"${BREW_TAPS[@]}"}
    print_brew_list brews ${BREW_BREWS[@]+"${BREW_BREWS[@]}"}
    print_brew_list casks ${BREW_CASKS[@]+"${BREW_CASKS[@]}"}
  } >> "$tmp"
  mv "$tmp" "$USER_CONFIG"
}

brew_config_add() {  # package
  local kind=brew
  brew list --cask "$1" >/dev/null 2>&1 && kind=cask
  brew_config_add_typed "$kind" "$1"
}

brew_config_remove() {  # package
  local package found=0
  local kept_brews=() kept_casks=() kept_packages=()
  for package in ${BREW_BREWS[@]+"${BREW_BREWS[@]}"}; do
    if [[ "$package" == "$1" ]]; then
      found=1
    else
      kept_brews+=("$package")
    fi
  done
  for package in ${BREW_CASKS[@]+"${BREW_CASKS[@]}"}; do
    if [[ "$package" == "$1" ]]; then
      found=1
    else
      kept_casks+=("$package")
    fi
  done
  for package in ${BREW_PACKAGES[@]+"${BREW_PACKAGES[@]}"}; do
    if [[ "$package" == "$1" ]]; then
      found=1
    else
      kept_packages+=("$package")
    fi
  done
  BREW_BREWS=(${kept_brews[@]+"${kept_brews[@]}"})
  BREW_CASKS=(${kept_casks[@]+"${kept_casks[@]}"})
  BREW_PACKAGES=(${kept_packages[@]+"${kept_packages[@]}"})
  ((found))
}

cmd_brew() {  # install|uninstall package
  local action="${1:-}" package="${2:-}"
  if [[ $# -ne 2 || ( "$action" != "install" && "$action" != "uninstall" ) ]]; then
    echo "usage: $(basename "$0") brew install|uninstall PACKAGE" >&2
    return 2
  fi
  if ! valid_brew_package "$package"; then
    echo "error: invalid Homebrew package name: $package" >&2
    return 2
  fi
  if ! have brew; then
    echo "error: Homebrew is not installed" >&2
    return 1
  fi

  case "$action" in
    install)
      if brew_package_installed "$package"; then
        echo "already installed: $package"
      else
        echo "$ brew install $package"
        brew install "$package" || return $?
        hash -r 2>/dev/null
      fi
      if brew_config_add "$package"; then
        save_brew_packages || return 1
        echo "added to $USER_CONFIG: $package"
      else
        echo "already configured: $package"
      fi
      ;;
    uninstall)
      if brew_package_installed "$package"; then
        echo "$ brew uninstall $package"
        brew uninstall "$package" || return $?
        hash -r 2>/dev/null
      else
        echo "not installed: $package"
      fi
      if brew_config_remove "$package"; then
        save_brew_packages || return 1
        echo "removed from $USER_CONFIG: $package"
      else
        echo "not configured: $package"
      fi
      ;;
  esac
}

cmd_project() {
  local action="${1:-}" root
  [[ $# -gt 0 ]] && shift
  case "$action" in
    add)
      root=$(cd "${1:-$PWD}" 2>/dev/null && pwd) || {
        echo "error: no such directory: ${1:-$PWD}" >&2; return 1; }
      if [[ ! -f "$root/$PROJECT_CONF_NAME" ]]; then
        echo "error: $root has no $PROJECT_CONF_NAME (create one: $(basename "$0") project init)" >&2
        return 1
      fi
      registry_add "$root"
      echo "registered: $root"
      ;;
    remove)
      if ! root=$(cd "${1:-$PWD}" 2>/dev/null && pwd); then
        # Directory is gone (the common reason to remove it): resolve the
        # argument to an absolute path textually so it can still match the
        # absolute paths stored in the registry.
        local arg parent
        arg="${1:-$PWD}"
        [[ "$arg" == /* ]] || arg="$PWD/$arg"
        arg="${arg%/}"
        if parent=$(cd -P "$(dirname "$arg")" 2>/dev/null && pwd); then
          root="${parent%/}/$(basename "$arg")"
        else
          root="$arg"
        fi
      fi
      if registry_remove "$root"; then
        echo "removed: $root"
      else
        echo "not registered: $root" >&2
        return 1
      fi
      ;;
    list)
      if [[ -f "$REGISTRY_FILE" ]]; then
        local line
        while IFS= read -r line || [[ -n "$line" ]]; do
          [[ -z "$line" || "$line" == \#* ]] && continue
          if [[ -d "$line" ]]; then
            echo "$line"
          else
            echo "$line  (missing — run '$(basename "$0") project prune')"
          fi
        done < "$REGISTRY_FILE"
      fi
      ;;
    prune)
      if [[ ! -f "$REGISTRY_FILE" ]]; then
        echo "nothing to prune"
        return 0
      fi
      local line removed=0
      local missing=()
      while IFS= read -r line || [[ -n "$line" ]]; do
        [[ -z "$line" || "$line" == \#* ]] && continue
        [[ -d "$line" ]] || missing+=("$line")
      done < "$REGISTRY_FILE"
      for line in ${missing[@]+"${missing[@]}"}; do
        registry_remove "$line"
        echo "pruned: $line"
        removed=$((removed + 1))
      done
      ((removed)) || echo "nothing to prune"
      ;;
    init)
      root=$(cd "${1:-$PWD}" 2>/dev/null && pwd) || {
        echo "error: no such directory: ${1:-$PWD}" >&2; return 1; }
      if [[ -f "$root/$PROJECT_CONF_NAME" ]]; then
        echo "$root/$PROJECT_CONF_NAME already exists"
      else
        write_project_conf_template "$root/$PROJECT_CONF_NAME"
        echo "created: $root/$PROJECT_CONF_NAME — edit SKILL_GROUPS, then run '$(basename "$0") --only projects'"
      fi
      registry_add "$root"
      echo "registered: $root"
      ;;
    refresh)
      # Resolve the start directory the same way 'project add' does (absolute
      # physical path), then walk up to the surrounding project so 'project
      # refresh' works from anywhere inside it — including with no PATH at all.
      local start
      start=$(cd "${1:-$PWD}" 2>/dev/null && pwd) || {
        echo "error: no such directory: ${1:-$PWD}" >&2; return 1; }
      root=$(find_project_root "$start") || {
        echo "error: no $PROJECT_CONF_NAME found in or above $start" >&2
        return 1
      }
      refresh_project "$root"
      ;;
    *)
      echo "usage: $(basename "$0") project add|remove|list|prune|init|refresh [PATH]" >&2
      return 2
      ;;
  esac
}

# Test hook: MANUL_LIB_ONLY=1 lets the test suite source the function
# definitions above without dispatching subcommands or running any steps.
# Normal executions never set it, so behavior is unchanged.
if [[ "${MANUL_LIB_ONLY:-0}" == "1" ]]; then
  # shellcheck disable=SC2317  # exit is reached only when executed, not sourced
  return 0 2>/dev/null || exit 0
fi

ONLY=()
SKIP_LIST=()

# `project`, `config`, and `brew install/uninstall` are standalone subcommands.
case "${1:-}" in
  project) shift; cmd_project "$@"; exit $? ;;
  config)  shift; cmd_config "$@";  exit $? ;;
  brew)
    case "${2:-}" in
      install|uninstall) shift; cmd_brew "$@"; exit $? ;;
    esac
    ;;
esac

# `init` is a bootstrap subcommand, not a step id. Pull it out before parsing
# so it isn't validated against the step registry. After init runs, the
# remaining args (usually none) drive a normal update.
RUN_INIT=0
init_filtered=()
for arg in "$@"; do
  if [[ "$arg" == "init" ]]; then RUN_INIT=1; else init_filtered+=("$arg"); fi
done
set -- ${init_filtered[@]+"${init_filtered[@]}"}

add_csv() {
  local arr_name="$1"
  local csv="$2"
  local IFS=','
  local item
  for item in $csv; do
    [[ -n "$item" ]] && eval "${arr_name}+=(\"\$item\")"
  done
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    -h|--help) usage; exit 0 ;;
    -V|--version) echo "manul $MANUL_VERSION"; exit 0 ;;
    -n|--dry-run) DRY_RUN=1; shift ;;
    -l|--list) list_steps; exit 0 ;;
    -o|--only)
      [[ $# -ge 2 ]] || { echo "error: --only requires an argument" >&2; exit 2; }
      add_csv ONLY "$2"; shift 2 ;;
    --only=*) add_csv ONLY "${1#--only=}"; shift ;;
    -s|--skip)
      [[ $# -ge 2 ]] || { echo "error: --skip requires an argument" >&2; exit 2; }
      add_csv SKIP_LIST "$2"; shift 2 ;;
    --skip=*) add_csv SKIP_LIST "${1#--skip=}"; shift ;;
    --) shift; while [[ $# -gt 0 ]]; do ONLY+=("$1"); shift; done ;;
    -*) echo "error: unknown option: $1" >&2; echo; usage >&2; exit 2 ;;
    *) ONLY+=("$1"); shift ;;
  esac
done

# Expand the deprecated Homebrew compatibility alias before validation and
# selection. The alias deliberately excludes brew-doctor: diagnostics remain a
# separate explicit choice.
BREW_ALIAS_STEPS=(brew-update brew-upgrade brew-casks brew-cleanup)
BREW_ALIAS_USED=0
EXPANDED_IDS=()
expand_brew_alias() {
  local item alias_step
  EXPANDED_IDS=()
  for item in "$@"; do
    if [[ "$item" == "brew" ]]; then
      BREW_ALIAS_USED=1
      for alias_step in "${BREW_ALIAS_STEPS[@]}"; do
        EXPANDED_IDS+=("$alias_step")
      done
    else
      EXPANDED_IDS+=("$item")
    fi
  done
}

expand_brew_alias ${ONLY[@]+"${ONLY[@]}"}
ONLY=(${EXPANDED_IDS[@]+"${EXPANDED_IDS[@]}"})
expand_brew_alias ${SKIP_LIST[@]+"${SKIP_LIST[@]}"}
SKIP_LIST=(${EXPANDED_IDS[@]+"${EXPANDED_IDS[@]}"})
expand_brew_alias ${SKIP_STEPS[@]+"${SKIP_STEPS[@]}"}
SKIP_STEPS=(${EXPANDED_IDS[@]+"${EXPANDED_IDS[@]}"})
if ((BREW_ALIAS_USED)); then
  echo "warning: 'brew' is deprecated; use brew-update, brew-upgrade, brew-casks, and brew-cleanup" >&2
fi

# Validate IDs against the step registry.
valid_id() {
  local needle="$1" entry id
  for entry in "${STEPS[@]}"; do
    id="${entry%%|*}"
    [[ "$id" == "$needle" ]] && return 0
  done
  return 1
}

for id in ${ONLY[@]+"${ONLY[@]}"} ${SKIP_LIST[@]+"${SKIP_LIST[@]}"}; do
  if ! valid_id "$id"; then
    echo "error: unknown step id: $id" >&2
    echo "run '$(basename "$0") --list' to see available IDs" >&2
    exit 2
  fi
done

# SKIP_STEPS comes from config — a stale entry only warns, never aborts.
for id in ${SKIP_STEPS[@]+"${SKIP_STEPS[@]}"}; do
  valid_id "$id" || echo "warning: unknown step id in SKIP_STEPS (config): $id" >&2
done

should_run() {
  local id="$1" x
  if ((${#ONLY[@]})); then
    local in_only=0
    for x in "${ONLY[@]}"; do [[ "$x" == "$id" ]] && { in_only=1; break; }; done
    ((in_only)) || return 1
  fi
  if ((${#SKIP_LIST[@]})); then
    for x in "${SKIP_LIST[@]}"; do [[ "$x" == "$id" ]] && return 1; done
  fi
  # Config-level skips apply only when the step wasn't explicitly requested
  # (an ONLY match above already implies an explicit request).
  if ((${#ONLY[@]} == 0)); then
    for x in ${SKIP_STEPS[@]+"${SKIP_STEPS[@]}"}; do
      [[ "$x" == "$id" ]] && return 1
    done
  fi
  return 0
}

# ---------- run ----------

# Auto-register the surrounding project (if any) so the projects step covers it.
if proj_root=$(find_project_root); then
  if ! registry_has "$proj_root"; then
    if ((DRY_RUN)); then
      printf '%s[dry-run]%s would register project: %s\n' "${YELLOW}" "${RESET}" "$proj_root"
    else
      registry_add "$proj_root"
      printf '%sregistered project for skill updates: %s%s\n' "${DIM}" "$proj_root" "${RESET}"
    fi
  fi
fi

# Bootstrap first when `init` was given, then fall through to the normal run.
if ((RUN_INIT)); then
  step "$C_INIT" "Init: install the full toolchain from scratch"
  do_init
fi

for entry in "${STEPS[@]}"; do
  IFS='|' read -r id color_var title <<< "$entry"
  should_run "$id" || continue
  step "${!color_var}" "$title"
  "do_${id//-/_}"
done

# ---------- summary ----------

# Tally the RESULTS lines into a single "N ok · N failed · N skipped" line
# (#44). Lines are matched by their leading symbol, not by color alone, so
# the counts stay correct when colors are disabled (NO_COLOR/non-tty, #37).
# Dry-run lines (➜) are intentionally left out of the tally.
summary_tally() {
  local ok=0 failed=0 skipped=0 line
  for line in ${RESULTS[@]+"${RESULTS[@]}"}; do
    case "$line" in
      "${GREEN}✓"*)  ok=$((ok+1)) ;;
      "${RED}✗"*)    failed=$((failed+1)) ;;
      "${YELLOW}⊘"*) skipped=$((skipped+1)) ;;
    esac
  done
  printf '  %s%d ok%s · %s%d failed%s · %s%d skipped%s\n' \
    "${GREEN}" "$ok" "${RESET}" "${RED}" "$failed" "${RESET}" \
    "${YELLOW}" "$skipped" "${RESET}"
}

echo
hr
printf '%sSummary%s\n' "${BOLD}" "${RESET}"
hr
if ((${#RESULTS[@]} == 0)); then
  printf '  %s(no steps ran — check --only/--skip)%s\n' "${DIM}" "${RESET}"
else
  for line in "${RESULTS[@]}"; do
    printf '  %s\n' "$line"
  done
  hr
  summary_tally
fi
hr

# After an `init` run, remind about the logins the installers can't do.
if ((RUN_INIT)); then
  print_auth_reminder
fi

# Exit nonzero when any step failed so scripted use can detect it (#32).
exit "$FAILED"
