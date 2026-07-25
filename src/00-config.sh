#!/usr/bin/env bash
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
