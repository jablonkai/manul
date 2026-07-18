#!/usr/bin/env bash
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
