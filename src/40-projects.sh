#!/usr/bin/env bash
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
