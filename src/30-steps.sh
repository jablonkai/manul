#!/usr/bin/env bash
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
