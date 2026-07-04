#!/usr/bin/env bash
# ---------- cleanup / maintenance steps ----------
do_cleanup() {
  cleanup_skip() {
    skip "$1" "$2" "no_summary"
  }

  # Per-tool cache-clean commands. Format: "RUN_LABEL|SKIP_LABEL|REASON|CMD"
  # — CMD is a space-separated command line, run (labelled RUN_LABEL) when
  # its first word is installed; otherwise the step is skipped as SKIP_LABEL
  # with REASON.
  local -a cleanup_cmds=(
    "npm cache clean|npm cache clean|npm not installed|npm cache clean --force"
    "pnpm store prune|pnpm store prune|pnpm not installed|pnpm store prune"
    "yarn cache clean|yarn cache clean|yarn not installed|yarn cache clean"
    "poetry cache clear|poetry cache clear|poetry not installed|poetry cache clear --all"
    "gem cleanup|gem cleanup|gem not installed|gem cleanup"
    "dotnet nuget locals all --clear|dotnet cache cleanup|dotnet not installed|dotnet nuget locals all --clear"
    "docker system prune -f|docker system prune|docker not installed|docker system prune -f"
  )

  # Cache directories, rm -rf'ed when present and skipped as SKIP_LABEL with
  # REASON otherwise. Format: "SKIP_LABEL|REASON|PATH" — PATH may end in a
  # glob and must live under $HOME (the run label is shown as ~/…).
  local -a cleanup_dirs=(
    # ~/.deno is the install dir, the cache lives in ~/Library/Caches/deno
    "deno cache cleanup|deno cache not found|$HOME/Library/Caches/deno"
    "bun cache cleanup|bun cache not found|$HOME/.bun/install/cache"
    "playwright cache cleanup|playwright cache not found|$HOME/Library/Caches/ms-playwright"
    "maven cache cleanup|maven cache not found|$HOME/.m2/repository"
    "gradle cache cleanup|gradle cache not found|$HOME/.gradle/caches"
    "cargo cache cleanup|cargo cache not found|$HOME/.cargo/registry/cache"
    "go cache cleanup|go cache not found|$HOME/Library/Caches/go-build"
    "cocoapods cache cleanup|cocoapods not found|$HOME/.cocoapods/repos"
    "xcode derived data cleanup|xcode not found|$HOME/Library/Developer/Xcode/DerivedData"
    # ~/.swiftpm holds configuration/security state, not cache — the cache
    # lives in ~/Library/Caches/org.swift.swiftpm
    "swiftpm cache cleanup|swiftpm cache not found|$HOME/Library/Caches/org.swift.swiftpm"
    "jetbrains cache cleanup|jetbrains cache not found|$HOME/Library/Caches/JetBrains"
    "android studio cache cleanup|android studio not found|$HOME/Library/Caches/Google/AndroidStudio*"
    "bazel cache cleanup|bazel not found|$HOME/.bazel"
    "pants cache cleanup|pants not found|$HOME/.cache/pants"
  )

  local entry run_label label reason cmd path
  for entry in "${cleanup_cmds[@]}"; do
    IFS='|' read -r run_label label reason cmd <<< "$entry"
    if have "${cmd%% *}"; then
      # $cmd is a space-separated command line; word-splitting is intended.
      # shellcheck disable=SC2086
      run "$run_label" $cmd
    else
      cleanup_skip "$label" "$reason"
    fi
  done

  # pip cache cleanup — pip with a pip3 fallback (macOS often ships only
  # pip3), so it doesn't fit the single-command table above.
  if have pip; then
    run "pip cache purge" pip cache purge
  elif have pip3; then
    run "pip3 cache purge" pip3 cache purge
  else
    cleanup_skip "pip cache purge" "pip/pip3 not installed"
  fi

  # Stop gradle daemons before the sweep below removes ~/.gradle/caches
  # (prevents lock issues). pkill also catches wrapper-launched daemons
  # that `gradle --stop` can't see.
  if [[ -d "$HOME/.gradle/caches" ]] && ((! DRY_RUN)); then
    if have gradle; then
      gradle --stop 2>/dev/null || true
    fi
    pkill -f GradleDaemon 2>/dev/null || true
  fi

  for entry in "${cleanup_dirs[@]}"; do
    IFS='|' read -r label reason path <<< "$entry"
    if [[ "$path" == *'*'* ]]; then
      if compgen -G "$path" > /dev/null 2>&1; then
        # Glob path; expansion is intended.
        # shellcheck disable=SC2086
        run "rm -rf ~${path#"$HOME"}" rm -rf $path
      else
        cleanup_skip "$label" "$reason"
      fi
    elif [[ -d "$path" ]]; then
      run "rm -rf ~${path#"$HOME"}" rm -rf "$path"
    else
      cleanup_skip "$label" "$reason"
    fi
  done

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
