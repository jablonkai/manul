#!/usr/bin/env bash
# manul — updates all dev tooling on this machine and keeps agent skills in
# sync, globally and per project. Each step is visually separated; failures in
# one step do not abort the rest. Run `manul --help` for options.

set -u

# Semver; bump in any PR that changes user-facing behavior. Releases are
# tagged vX.Y.Z on main to match (see README "Versioning and releases").
MANUL_VERSION="0.2.0"
readonly MANUL_VERSION

# =========================================================================
# DEFAULT CONFIG
# Everything in this section can be overridden (or extended with +=) from
# the user config: ${MANUL_CONFIG_DIR:-~/.config/manul}/config.sh — created
# and opened by `manul config`. Step order and the step implementations
# stay script-owned. Must stay bash 3.2 compatible (init runs pre-Homebrew).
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
MANUL_CONFIG_DIR="${MANUL_CONFIG_DIR:-$HOME/.config/manul}"
USER_CONFIG="$MANUL_CONFIG_DIR/config.sh"
REGISTRY_FILE="$MANUL_CONFIG_DIR/projects"
PROJECT_CONF_NAME=".manul.conf"
DEFAULT_PROJECT_TARGETS=(claude-code agents)

if [[ -f "$USER_CONFIG" ]]; then
  # shellcheck disable=SC1090
  source "$USER_CONFIG"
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
  "brew|C_HOMEBREW|Homebrew: update + upgrade + cleanup"
  "android|C_ANDROID|Android: CLI update + SDK packages update"
  "android-skills|C_ANDROID|Android skills: install/update via android skills add"
  "flutter|C_FLUTTER|Flutter: upgrade"
  "sdk|C_SDKMAN|SDKMAN: selfupdate + update + upgrade + install/upgrade + warm-up kotlintoolchain"
  "rust|C_RUST|Rust toolchain: rustup update"
  "pipx|C_PYTHON|pipx: upgrade all packages"
  "gh-ext|C_GITHUB|GitHub CLI extensions: upgrade all"
  "skills|C_SKILLS|Agent skills: install/update via gh skill"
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
  if ((DRY_RUN)); then
    printf '%s[dry-run]%s %s$ %s%s\n' "${YELLOW}" "${RESET}" "${DIM}" "$*" "${RESET}"
    RESULTS+=("${YELLOW}➜${RESET} ${CURRENT_COLOR}${label}${RESET} ${DIM}(dry-run)${RESET}")
    return 0
  fi
  printf '%s$ %s%s\n' "${DIM}" "$*" "${RESET}"
  start=$(date +%s)
  "$@"
  local rc=$?
  if [[ "$rc" == "0" ]]; then status="ok"; else status="fail"; fi
  end=$(date +%s)
  dur=$((end - start))
  if [[ "$status" == "ok" ]]; then
    printf '%s✓ %s%s %s(%ds)%s\n' "${GREEN}" "$label" "${RESET}" "${DIM}" "$dur" "${RESET}"
    RESULTS+=("${GREEN}✓${RESET} ${CURRENT_COLOR}${label}${RESET} ${DIM}(${dur}s)${RESET}")
  else
    FAILED=1
    printf '%s✗ %s%s %s(%ds)%s\n' "${RED}" "$label" "${RESET}" "${DIM}" "$dur" "${RESET}"
    RESULTS+=("${RED}✗${RESET} ${CURRENT_COLOR}${label}${RESET} ${DIM}(${dur}s)${RESET}")
  fi
}

skip() {
  local label="$1"
  local reason="$2"
  local no_summary="${3:-}"
  printf '%s⊘ %s — %s%s\n' "${YELLOW}" "$label" "$reason" "${RESET}"
  [[ -z "$no_summary" ]] && RESULTS+=("${YELLOW}⊘${RESET} ${CURRENT_COLOR}${label}${RESET} ${DIM}(skipped: ${reason})${RESET}")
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

do_brew() {
  if have brew; then
    # Newer Homebrew prompts for confirmation before some upgrades (e.g. casks).
    # Feed `yes` on stdin so any such prompt is auto-accepted and the step runs
    # unattended. Mirrors the sdk_auto pattern in do_sdk. brew reads password /
    # sudo prompts from the tty, not stdin, so this only answers y/N questions.
    brew_auto() { yes 2>/dev/null | brew "$@"; }

    # --verbose so fetched taps / up-to-date lines are always visible.
    run "brew update"  brew_auto update --verbose
    run "brew upgrade" brew_auto upgrade --verbose
    run "brew cleanup --prune" brew_auto cleanup --prune=all
  else
    skip "brew" "not installed"
  fi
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
  if ! have android; then
    skip "android skills" "android not installed"
    return
  fi

  resolve_skills ${ENABLED_GROUPS[@]+"${ENABLED_GROUPS[@]}"} -- \
    ${EXTRA_SKILLS[@]+"${EXTRA_SKILLS[@]}"} || { skip "android skills" "unknown group in ENABLED_GROUPS"; return; }

  if ((${#RESOLVED_ANDROID_SKILLS[@]} == 0)); then
    skip "android skills" "no android skills in enabled groups"
    return
  fi

  local target agents=""
  for target in "${SKILL_TARGETS[@]}"; do
    agents+="${agents:+,}$target"
  done

  if [[ -z "$agents" ]]; then
    skip "android skills add" "no targets in SKILL_TARGETS"
    return
  fi

  local skill
  for skill in "${RESOLVED_ANDROID_SKILLS[@]}"; do
    run "android skills add $skill → $agents" \
      android skills add "$skill" --agent="$agents"
  done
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

# Installs a gh skill into an explicit directory, then updates it in place.
# Used for project-local skills and any custom-dir target.
install_gh_skill_dir() {  # repo skill_path dir label
  local repo="$1" path="$2" dir="$3" label="$4"
  local skill_name="${path##*/}"
  if [[ ! -f "$dir/$skill_name/SKILL.md" ]]; then
    run "gh skill install $skill_name → $label" \
      gh skill install "$repo" "$path" --dir "$dir" --force
  else
    skip "gh skill install $skill_name → $label" "already installed, will update" "no_summary"
    run_if_changed "gh skill update $skill_name → $label" "$dir/$skill_name" \
      gh skill update "$skill_name" --dir "$dir" --all
  fi
}

do_skills() {
  if ! have gh; then
    skip "gh skill" "gh CLI not installed"
    return
  fi

  resolve_skills ${ENABLED_GROUPS[@]+"${ENABLED_GROUPS[@]}"} -- \
    ${EXTRA_SKILLS[@]+"${EXTRA_SKILLS[@]}"} || { skip "gh skill" "unknown group in ENABLED_GROUPS"; return; }

  if ((${#RESOLVED_GH_SKILLS[@]} == 0)); then
    skip "gh skill" "no gh skills in enabled groups"
    return
  fi

  local entry repo path target skill_name target_dir
  local known_dir common_dir
  local placement_args

  for entry in "${RESOLVED_GH_SKILLS[@]}"; do
    IFS='|' read -r repo path <<< "$entry"
    skill_name="${path##*/}"
    known_dir=""
    common_dir=""

    for target in "${SKILL_TARGETS[@]}"; do
      target_dir=$(agent_skills_dir "$target") || {
        echo "unknown SKILL_TARGETS entry: $target" >&2
        continue
      }

      # `common` (~/.agents/skills) is a custom directory for `gh skill`,
      # so use `--dir` together with `--agent universal` (the matching agent
      # name). Other targets are known agents — use `--agent --scope`.
      if [[ "$target" == "common" ]]; then
        placement_args=(--agent universal --dir "$target_dir")
      else
        placement_args=(--agent "$target" --scope user)
      fi

      if [[ ! -f "$target_dir/$skill_name/SKILL.md" ]]; then
        # --force overwrites without prompting. A skill whose upstream
        # frontmatter is broken fails install (leaving a partial dir with no
        # SKILL.md), so the guard above re-runs install on every pass; without
        # --force that re-run hangs on an interactive "Overwrite? (y/N)" prompt
        # in unattended runs. The failure is still recorded in the summary.
        run "gh skill install $skill_name → $target" \
          gh skill install "$repo" "$path" "${placement_args[@]}" --force
      else
        skip "gh skill install $skill_name → $target" "already installed, will update" "no_summary"
        if [[ "$target" == "common" ]]; then
          common_dir="$target_dir"
        else
          [[ -z "$known_dir" ]] && known_dir="$target_dir"
        fi
      fi
    done

    # `gh skill update --all` scans known agent host dirs automatically;
    # for the `common` custom dir we need an explicit `--dir` update.
    if [[ -n "$known_dir" ]]; then
      run_if_changed "gh skill update $skill_name" "$known_dir/$skill_name" \
        gh skill update "$skill_name" --all
    fi
    if [[ -n "$common_dir" ]]; then
      run_if_changed "gh skill update $skill_name → common" "$common_dir/$skill_name" \
        gh skill update "$skill_name" --dir "$common_dir" --all
    fi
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
  local root="$1" proj_label target dir entry repo path name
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

  if ((${#RESOLVED_GH_SKILLS[@]})); then
    if have gh; then
      for target in ${PROJ_TARGETS[@]+"${PROJ_TARGETS[@]}"}; do
        dir=$(project_skills_dir "$target" "$root") || {
          echo "warning: unknown project target '$target' in $root" >&2
          continue
        }
        for entry in "${RESOLVED_GH_SKILLS[@]}"; do
          IFS='|' read -r repo path <<< "$entry"
          install_gh_skill_dir "$repo" "$path" "$dir" "$proj_label/$target"
        done
      done
    else
      skip "project $proj_label (gh skills)" "gh CLI not installed"
    fi
  fi

  # Android skills — the android CLI manages its own per-project layout, so
  # hand it the project root instead of a --dir.
  if ((${#RESOLVED_ANDROID_SKILLS[@]})); then
    if have android; then
      for name in "${RESOLVED_ANDROID_SKILLS[@]}"; do
        run "android skills add $name → $proj_label" \
          android skills add "$name" --agent=claude-code --project="$root"
      done
    else
      skip "project $proj_label (android skills)" "android not installed"
    fi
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

do_cleanup() {
  cleanup_skip() {
    skip "$1" "$2" "no_summary"
  }

  # npm cache cleanup
  if have npm; then
    run "npm cache clean" npm cache clean --force
  else
    cleanup_skip "npm cache clean" "npm not installed"
  fi

  # pnpm cache cleanup
  if have pnpm; then
    run "pnpm store prune" pnpm store prune
  else
    cleanup_skip "pnpm store prune" "pnpm not installed"
  fi

  # Yarn cache cleanup
  if have yarn; then
    run "yarn cache clean" yarn cache clean
  else
    cleanup_skip "yarn cache clean" "yarn not installed"
  fi

  # Deno cache cleanup (~/.deno is the install dir, the cache lives in ~/Library/Caches/deno)
  if [[ -d "$HOME/Library/Caches/deno" ]]; then
    run "rm -rf ~/Library/Caches/deno" rm -rf "$HOME"/Library/Caches/deno
  else
    cleanup_skip "deno cache cleanup" "deno cache not found"
  fi

  # Bun cache cleanup
  if [[ -d "$HOME/.bun/install/cache" ]]; then
    run "rm -rf ~/.bun/install/cache" rm -rf "$HOME"/.bun/install/cache
  else
    cleanup_skip "bun cache cleanup" "bun cache not found"
  fi

  # Playwright cache cleanup
  if [[ -d "$HOME/Library/Caches/ms-playwright" ]]; then
    run "rm -rf ~/Library/Caches/ms-playwright" rm -rf "$HOME"/Library/Caches/ms-playwright
  else
    cleanup_skip "playwright cache cleanup" "playwright cache not found"
  fi

  # pip cache cleanup
  if have pip; then
    run "pip cache purge" pip cache purge
  elif have pip3; then
    run "pip3 cache purge" pip3 cache purge
  else
    cleanup_skip "pip cache purge" "pip/pip3 not installed"
  fi

  # Poetry cache cleanup
  if have poetry; then
    run "poetry cache clear" poetry cache clear --all
  else
    cleanup_skip "poetry cache clear" "poetry not installed"
  fi

  # Gem cache cleanup
  if have gem; then
    run "gem cleanup" gem cleanup
  else
    cleanup_skip "gem cleanup" "gem not installed"
  fi

  # Maven cache cleanup
  if [[ -d "$HOME/.m2/repository" ]]; then
    run "rm -rf ~/.m2/repository" rm -rf "$HOME"/.m2/repository
  else
    cleanup_skip "maven cache cleanup" "maven cache not found"
  fi

  # Gradle cache cleanup
  if [[ -d "$HOME/.gradle/caches" ]]; then
    # Stop gradle daemons if running (prevents lock issues). pkill also
    # catches wrapper-launched daemons that `gradle --stop` can't see.
    if ((! DRY_RUN)); then
      if have gradle; then
        gradle --stop 2>/dev/null || true
      fi
      pkill -f GradleDaemon 2>/dev/null || true
    fi
    run "rm -rf ~/.gradle/caches" rm -rf "$HOME"/.gradle/caches
  else
    cleanup_skip "gradle cache cleanup" "gradle cache not found"
  fi

  # Cargo cache cleanup
  if [[ -d "$HOME/.cargo/registry/cache" ]]; then
    run "rm -rf ~/.cargo/registry/cache" rm -rf "$HOME"/.cargo/registry/cache
  else
    cleanup_skip "cargo cache cleanup" "cargo cache not found"
  fi

  # Go cache cleanup
  if [[ -d "$HOME/Library/Caches/go-build" ]]; then
    run "rm -rf ~/Library/Caches/go-build" rm -rf "$HOME"/Library/Caches/go-build
  else
    cleanup_skip "go cache cleanup" "go cache not found"
  fi

  # CocoaPods cache cleanup
  if [[ -d "$HOME/.cocoapods/repos" ]]; then
    run "rm -rf ~/.cocoapods/repos" rm -rf "$HOME"/.cocoapods/repos
  else
    cleanup_skip "cocoapods cache cleanup" "cocoapods not found"
  fi

  # Xcode Derived Data cleanup
  if [[ -d "$HOME/Library/Developer/Xcode/DerivedData" ]]; then
    run "rm -rf ~/Library/Developer/Xcode/DerivedData" rm -rf "$HOME"/Library/Developer/Xcode/DerivedData
  else
    cleanup_skip "xcode derived data cleanup" "xcode not found"
  fi

  # .NET cache cleanup
  if have dotnet; then
    run "dotnet nuget locals all --clear" dotnet nuget locals all --clear
  else
    cleanup_skip "dotnet cache cleanup" "dotnet not installed"
  fi

  # SwiftPM cache cleanup (~/.swiftpm holds configuration/security state,
  # not cache — the cache lives in ~/Library/Caches/org.swift.swiftpm)
  if [[ -d "$HOME/Library/Caches/org.swift.swiftpm" ]]; then
    run "rm -rf ~/Library/Caches/org.swift.swiftpm" rm -rf "$HOME"/Library/Caches/org.swift.swiftpm
  else
    cleanup_skip "swiftpm cache cleanup" "swiftpm cache not found"
  fi

  # JetBrains IDE caches cleanup
  if [[ -d "$HOME/Library/Caches/JetBrains" ]]; then
    run "rm -rf ~/Library/Caches/JetBrains" rm -rf "$HOME"/Library/Caches/JetBrains
  else
    cleanup_skip "jetbrains cache cleanup" "jetbrains cache not found"
  fi

  # Android Studio cache cleanup
  if compgen -G "$HOME/Library/Caches/Google/AndroidStudio*" > /dev/null 2>&1; then
    run "rm -rf ~/Library/Caches/Google/AndroidStudio*" rm -rf "$HOME"/Library/Caches/Google/AndroidStudio*
  else
    cleanup_skip "android studio cache cleanup" "android studio not found"
  fi

  # Bazel cache cleanup
  if [[ -d "$HOME/.bazel" ]]; then
    run "rm -rf ~/.bazel" rm -rf "$HOME"/.bazel
  else
    cleanup_skip "bazel cache cleanup" "bazel not found"
  fi

  # Pants cache cleanup
  if [[ -d "$HOME/.cache/pants" ]]; then
    run "rm -rf ~/.cache/pants" rm -rf "$HOME"/.cache/pants
  else
    cleanup_skip "pants cache cleanup" "pants not found"
  fi

  # Docker cache cleanup
  if have docker; then
    run "docker system prune -f" docker system prune -f
  else
    cleanup_skip "docker system prune" "docker not installed"
  fi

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
# Users can pin an installer to an expected SHA-256 via MANUL_PIN_SHA256 in
# ~/.config/manul/config.sh — entries are "label|sha256", e.g.:
#   MANUL_PIN_SHA256=("android|<sha>" "gen-ai|<sha>" "sdkman|<sha>")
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
# for the host arch from Flutter's release manifest. jq is pulled via brew if
# missing; brew is already present by the time this runs.
install_flutter() {
  local arch json base archive url tmp
  case "$(uname -m)" in
    arm64|aarch64) arch=arm64 ;;
    *)             arch=x64 ;;
  esac
  have jq || brew install jq >/dev/null 2>&1 || true
  json=$(curl -fsSL https://storage.googleapis.com/flutter_infra_release/releases/releases_macos.json) || return 1
  base=$(printf '%s' "$json" | jq -r '.base_url')
  archive=$(printf '%s' "$json" | jq -r --arg a "$arch" \
    '.current_release.stable as $h | .releases[] | select(.hash==$h and .dart_sdk_arch==$a) | .archive' | head -1)
  [[ -n "$base" && -n "$archive" && "$archive" != "null" ]] || return 1
  url="$base/$archive"
  tmp=$(mktemp -d) || return 1
  if ! curl -fsSL "$url" -o "$tmp/flutter.zip"; then rm -rf "$tmp"; return 1; fi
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
except those in SKIP_STEPS (default: cleanup — it wipes dependency caches,
run it explicitly with '$(basename "$0") cleanup' when you want it).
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

${BOLD}Subcommands:${RESET}
  init                  Install the full toolchain from scratch, then run a
                        normal update. Installs (idempotently): Xcode Command
                        Line Tools, Homebrew, git, the INIT_BREW_FORMULAS and
                        INIT_BREW_CASKS package lists (node, pipx, uv, gh, mo,
                        the agent CLIs, rtk), wires rtk hooks (RTK_AGENTS),
                        Android CLI + 'android init' + Android SDK
                        (ANDROID_SDK_PACKAGES), gen-ai, ctx7, playwright-cli,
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
  config                Create the user config from a template if missing, then
                        open it in \$EDITOR ('config --path' prints its location)

${BOLD}Configuration:${RESET}
  User config:     $USER_CONFIG
  Project config:  <project>/$PROJECT_CONF_NAME
  Skill groups:    ${GROUP_IDS[*]}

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

  # Only Homebrew + Flutter
  $(basename "$0") brew flutter
  $(basename "$0") --only brew,flutter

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
# manul user config — sourced by manul after its built-in defaults, so plain
# bash assignments override and `+=` extends. Only configuration belongs here
# (variables); step order and step implementations live in the script.
# Available knobs: SKILL_TARGETS, ENABLED_GROUPS, SKILL_GROUP_*, GROUP_IDS,
# EXTRA_SKILLS, AGENTS, SKIP_STEPS, ANDROID_SDK_PACKAGES, FLUTTER_DIR,
# SOURCE_REPO, AGENTS_PATH, CLAUDE_MD_PATH, INIT_BREW_FORMULAS,
# INIT_BREW_CASKS, RTK_AGENTS.

# Only install these skill groups globally (default: all groups):
#ENABLED_GROUPS=(base kmp android flutter)

# Skip steps by default (--only <step> still runs them explicitly).
# Built-in default is SKIP_STEPS=(cleanup); assigning here replaces it:
#SKIP_STEPS=(macos cleanup)

# Add one-off skills outside any group ("gh:REPO|PATH" or "android:NAME"):
#EXTRA_SKILLS=("gh:owner/repo|skills/my-skill")

# Extend an existing group:
#SKILL_GROUP_base+=("gh:owner/repo|skills/another-skill")

# Define a custom group (register it in GROUP_IDS so --help lists it):
#SKILL_GROUP_web=("gh:owner/repo|skills/react-skill")
#GROUP_IDS+=(web)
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

# `project` and `config` are standalone subcommands — dispatch and exit.
case "${1:-}" in
  project) shift; cmd_project "$@"; exit $? ;;
  config)  shift; cmd_config "$@";  exit $? ;;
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
