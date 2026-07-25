#!/usr/bin/env bash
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
