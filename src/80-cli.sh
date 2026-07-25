#!/usr/bin/env bash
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
