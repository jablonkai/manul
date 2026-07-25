#!/usr/bin/env bash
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
