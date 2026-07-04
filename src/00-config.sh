#!/usr/bin/env bash
set -u

# Semver; bump in any PR that changes user-facing behavior. Releases are
# tagged vX.Y.Z on main to match (see README "Versioning and releases").
MANUL_VERSION="0.2.1"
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

# Target agents every skill gets installed into globally.
# Names follow the `android skills add --agent` convention. The `gh skill`
# step remaps `common` → `universal` since gh uses that name for the same
# shared `~/.agents/skills` location.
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
# Skills are organized into named groups so machines (ENABLED_GROUPS) and
# projects (.manul.conf → SKILL_GROUPS) can pick only what they need.
# Entry format — the type prefix decides the installer:
#   "gh:REPO|SKILL_PATH"  installed via `gh skill`
#       REPO        OWNER/REPO on GitHub
#       SKILL_PATH  directory of the skill inside the repo (contains SKILL.md)
#   "android:NAME"        installed via `android skills add`
# Group names must be valid bash identifiers (lowercase + digits + _).

SKILL_GROUP_base=(
  # anthropics/skills
  "gh:anthropics/skills|skills/algorithmic-art"
  "gh:anthropics/skills|skills/canvas-design"
  "gh:anthropics/skills|skills/doc-coauthoring"
  "gh:anthropics/skills|skills/docx"
  "gh:anthropics/skills|skills/frontend-design"
  "gh:anthropics/skills|skills/pdf"
  "gh:anthropics/skills|skills/pptx"
  "gh:anthropics/skills|skills/skill-creator"
  "gh:anthropics/skills|skills/theme-factory"
  "gh:anthropics/skills|skills/web-artifacts-builder"
  "gh:anthropics/skills|skills/webapp-testing"
  "gh:anthropics/skills|skills/xlsx"

  # github/awesome-copilot
  "gh:github/awesome-copilot|skills/draw-io-diagram-generator"
  "gh:github/awesome-copilot|skills/gdpr-compliant"
  "gh:github/awesome-copilot|skills/gh-cli"

  # jablonkai/agent-tools
  "gh:jablonkai/agent-tools|skills/code-analyzer"
  "gh:jablonkai/agent-tools|skills/duv"
  "gh:jablonkai/agent-tools|skills/emu-branding"
  "gh:jablonkai/agent-tools|skills/github-commit-pr"
  "gh:jablonkai/agent-tools|skills/github-do-issue"
  "gh:jablonkai/agent-tools|skills/github-fix-action-error"
  "gh:jablonkai/agent-tools|skills/github-issues"
  "gh:jablonkai/agent-tools|skills/markitdown"

  # microsoft/playwright-cli
  "gh:microsoft/playwright-cli|skills/playwright-cli"

  # upstash/context7
  "gh:upstash/context7|skills/context7-cli"
  "gh:upstash/context7|skills/find-docs"
)

SKILL_GROUP_kmp=(
  # chrisbanes/skills
  "gh:chrisbanes/skills|skills/compose-animations"
  "gh:chrisbanes/skills|skills/compose-focus-navigation"
  "gh:chrisbanes/skills|skills/compose-modifier-and-layout-style"
  "gh:chrisbanes/skills|skills/compose-recomposition-performance"
  "gh:chrisbanes/skills|skills/compose-side-effects"
  "gh:chrisbanes/skills|skills/compose-slot-api-pattern"
  "gh:chrisbanes/skills|skills/compose-stability-diagnostics"
  "gh:chrisbanes/skills|skills/compose-state-authoring"
  "gh:chrisbanes/skills|skills/compose-state-deferred-reads"
  "gh:chrisbanes/skills|skills/compose-state-holder-ui-split"
  "gh:chrisbanes/skills|skills/compose-state-hoisting"
  "gh:chrisbanes/skills|skills/compose-ui-testing-patterns"
  "gh:chrisbanes/skills|skills/kotlin-coroutines-structured-concurrency"
  "gh:chrisbanes/skills|skills/kotlin-flow-state-event-modeling"
  "gh:chrisbanes/skills|skills/kotlin-multiplatform-expect-actual"
  "gh:chrisbanes/skills|skills/kotlin-types-value-class"
  "gh:chrisbanes/skills|skills/shepherd"
)

SKILL_GROUP_android=(
  # android/skills gh entries are covered by the android CLI equivalents below
  "android:adaptive"
  "android:android-cli"
  "android:appfunctions"
  "android:edge-to-edge"
  "android:navigation-3"
  "android:perfetto-sql"
  "android:perfetto-trace-analysis"
  "android:r8-analyzer"
  "android:styles"
  "android:testing-setup"
  "android:verified-email"
)

SKILL_GROUP_flutter=(
  # dart-lang/skills
  "gh:dart-lang/skills|skills/dart-add-unit-test"
  "gh:dart-lang/skills|skills/dart-build-cli-app"
  "gh:dart-lang/skills|skills/dart-collect-coverage"
  "gh:dart-lang/skills|skills/dart-fix-runtime-errors"
  "gh:dart-lang/skills|skills/dart-generate-test-mocks"
  "gh:dart-lang/skills|skills/dart-migrate-to-checks-package"
  "gh:dart-lang/skills|skills/dart-resolve-package-conflicts"
  "gh:dart-lang/skills|skills/dart-run-static-analysis"
  "gh:dart-lang/skills|skills/dart-use-pattern-matching"

  # flutter/skills
  "gh:flutter/skills|skills/flutter-accessibility-audit"
  "gh:flutter/skills|skills/flutter-add-integration-test"
  "gh:flutter/skills|skills/flutter-add-widget-preview"
  "gh:flutter/skills|skills/flutter-add-widget-test"
  "gh:flutter/skills|skills/flutter-apply-architecture-best-practices"
  "gh:flutter/skills|skills/flutter-build-responsive-layout"
  "gh:flutter/skills|skills/flutter-fix-layout-issues"
  "gh:flutter/skills|skills/flutter-implement-json-serialization"
  "gh:flutter/skills|skills/flutter-setup-declarative-routing"
  "gh:flutter/skills|skills/flutter-setup-localization"
  "gh:flutter/skills|skills/flutter-use-http-package"
)

SKILL_GROUP_firebase=(
  # firebase/agent-skills
  "gh:firebase/agent-skills|skills/firebase-ai-logic-basics"
  "gh:firebase/agent-skills|skills/firebase-app-hosting-basics"
  "gh:firebase/agent-skills|skills/firebase-auth-basics"
  "gh:firebase/agent-skills|skills/firebase-basics"
  "gh:firebase/agent-skills|skills/firebase-crashlytics"
  "gh:firebase/agent-skills|skills/firebase-data-connect-basics"
  "gh:firebase/agent-skills|skills/firebase-firestore"
  "gh:firebase/agent-skills|skills/firebase-firestore-standard"
  "gh:firebase/agent-skills|skills/firebase-hosting-basics"
  "gh:firebase/agent-skills|skills/firebase-remote-config-basics"
  "gh:firebase/agent-skills|skills/firebase-security-rules-auditor"
  "gh:firebase/agent-skills|skills/xcode-project-setup"
)

SKILL_GROUP_obsidian=(
  # kepano/obsidian-skills
  "gh:kepano/obsidian-skills|skills/defuddle"
  "gh:kepano/obsidian-skills|skills/json-canvas"
  "gh:kepano/obsidian-skills|skills/obsidian-bases"
  "gh:kepano/obsidian-skills|skills/obsidian-cli"
  "gh:kepano/obsidian-skills|skills/obsidian-markdown"
)

SKILL_GROUP_genai=(
  # PicsArt/gen-ai-skills
  "gh:PicsArt/gen-ai-skills|skills/agency-brand-scoping"
  "gh:PicsArt/gen-ai-skills|skills/agency-client-handoff"
  "gh:PicsArt/gen-ai-skills|skills/agency-multi-brand-pack"
  "gh:PicsArt/gen-ai-skills|skills/agency-pitch-mockups"
  "gh:PicsArt/gen-ai-skills|skills/dev-app-assets"
  "gh:PicsArt/gen-ai-skills|skills/dev-avatar-service"
  "gh:PicsArt/gen-ai-skills|skills/dev-screenshot-beautifier"
  "gh:PicsArt/gen-ai-skills|skills/enterprise-brand-governor"
  "gh:PicsArt/gen-ai-skills|skills/enterprise-pinned-registry"
  "gh:PicsArt/gen-ai-skills|skills/enterprise-press-batch"
  "gh:PicsArt/gen-ai-skills|skills/gen-ai-explainer"
  "gh:PicsArt/gen-ai-skills|skills/gen-ai-persona-creation"
  "gh:PicsArt/gen-ai-skills|skills/gen-ai-use"
  "gh:PicsArt/gen-ai-skills|skills/marketer-ad-variant-factory"
  "gh:PicsArt/gen-ai-skills|skills/marketer-localize-campaign"
  "gh:PicsArt/gen-ai-skills|skills/multi-channel-bundle"
  "gh:PicsArt/gen-ai-skills|skills/product-photo-studio"
  "gh:PicsArt/gen-ai-skills|skills/prosumer-headshot-studio"
  "gh:PicsArt/gen-ai-skills|skills/text-to-visual"
)

SKILL_GROUP_video=(
  # heygen-com/hyperframes
  "gh:heygen-com/hyperframes|skills/animejs"
  "gh:heygen-com/hyperframes|skills/contribute-catalog"
  "gh:heygen-com/hyperframes|skills/css-animations"
  "gh:heygen-com/hyperframes|skills/gsap"
  "gh:heygen-com/hyperframes|skills/hyperframes"
  "gh:heygen-com/hyperframes|skills/hyperframes-cli"
  "gh:heygen-com/hyperframes|skills/hyperframes-media"
  "gh:heygen-com/hyperframes|skills/hyperframes-registry"
  "gh:heygen-com/hyperframes|skills/lottie"
  "gh:heygen-com/hyperframes|skills/remotion-to-hyperframes"
  "gh:heygen-com/hyperframes|skills/tailwind"
  "gh:heygen-com/hyperframes|skills/three"
  "gh:heygen-com/hyperframes|skills/typegpu"
  "gh:heygen-com/hyperframes|skills/waapi"
  "gh:heygen-com/hyperframes|skills/website-to-hyperframes"
)

# All known groups (listed in --help; user config may append its own).
GROUP_IDS=(base kmp android flutter firebase obsidian genai video)

# Groups installed globally (into SKILL_TARGETS) by the skills and
# android-skills steps. Default: everything — the historical update-all set.
ENABLED_GROUPS=(base kmp android flutter firebase obsidian genai video)

# One-off skill entries outside any group (same prefixed format as groups).
EXTRA_SKILLS=()

# ---------- step parameters ----------
# Step ids skipped by default. A step explicitly requested via --only or as a
# positional argument still runs. The cleanup step is destructive (wipes
# Maven/Gradle/CocoaPods/SwiftPM caches and ~/Library/Caches), so it is
# opt-in: run it via `manul cleanup` or `manul --only cleanup`.
SKIP_STEPS=(cleanup)

# Android SDK packages `manul init` installs. Bump the API level here when a
# newer stable platform is needed.
ANDROID_SDK_PACKAGES=(platform-tools emulator platforms/android-35 build-tools/35.0.0)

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

# Maps each supported global target name to its on-disk skills directory.
agent_skills_dir() {
  case "$1" in
    claude-code)    echo "$HOME/.claude/skills" ;;
    antigravity)    echo "$HOME/.gemini/antigravity/skills" ;;
    common)         echo "$HOME/.agents/skills" ;;
    *)              return 1 ;;
  esac
}

# Maps project target names to skills directories inside a project.
project_skills_dir() {  # target project_root
  case "$1" in
    claude-code)    echo "$2/.claude/skills" ;;
    agents)         echo "$2/.agents/skills" ;;
    *)              return 1 ;;
  esac
}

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

# Applies one parsed config entry to the DEFAULT CONFIG variables above.
# Unknown keys/sections are errors so typos don't get silently ignored.
# For kind=array the items arrive via TOML_ITEMS[].
_toml_apply() {  # file lineno section key kind value
  local file="$1" lineno="$2" section="$3" key="$4" kind="$5" value="$6"
  local array_var="" scalar_var="" append=0 known gid item quoted=""
  local re_group='^[a-z][a-z0-9_]*$'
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
# GROUP_IDS); [skill_groups_extra] entries append to a group instead.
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
        skill_groups|skill_groups_extra) ;;
        *) _toml_err "$file" "$lineno" "unknown section [$section]"; return 1 ;;
      esac
      continue
    fi

    if [[ "$line" =~ $re_kv ]]; then
      key="${BASH_REMATCH[1]}"
      rhs="${BASH_REMATCH[2]}"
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

if [[ -f "$USER_CONFIG" ]]; then
  load_user_config_toml "$USER_CONFIG" || exit 1
elif [[ -f "$MANUL_CONFIG_DIR/config.sh" ]]; then
  printf "manul: WARNING: legacy config at %s is no longer loaded — migrate it to %s ('manul config' creates a template)\n" \
    "$MANUL_CONFIG_DIR/config.sh" "$USER_CONFIG" >&2
fi
