#!/usr/bin/env bash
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
# manul user config (TOML) — loaded after the built-in defaults; assignments
# here replace the default value. Supported syntax: key = "string",
# key = ["item", ...] (multi-line OK), # comments, and the [skill_groups] /
# [skill_groups_extra] tables. Only configuration belongs here; step order
# and step implementations live in the script.
# Top-level keys: skill_targets, enabled_groups, extra_skills, agents,
# skip_steps, android_sdk_packages, flutter_dir, source_repo, agents_path,
# claude_md_path, manul_repo, manul_install_path, init_brew_formulas,
# init_brew_casks, rtk_agents, pin_sha256.

# Only install these skill groups globally (default: all groups):
#enabled_groups = ["base", "kmp", "android", "flutter"]

# Skip steps by default (--only <step> still runs them explicitly).
# Built-in default is ["cleanup"]; assigning here replaces it:
#skip_steps = ["macos", "cleanup"]

# Add one-off skills outside any group ("gh:REPO|PATH" or "android:NAME"):
#extra_skills = ["gh:owner/repo|skills/my-skill"]

# Pin init installers to an expected SHA-256 ("label|sha256");
# labels: android, gen-ai, sdkman, flutter:
#pin_sha256 = ["sdkman|<sha256>", "flutter|<sha256>"]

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
