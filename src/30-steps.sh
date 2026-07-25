#!/usr/bin/env bash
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
