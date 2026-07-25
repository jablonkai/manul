#!/usr/bin/env bats
# Tests for manul.sh's pure resolution/registry logic. The script is sourced
# with MANUL_LIB_ONLY=1 so only function definitions load (no steps run), and
# MANUL_CONFIG_DIR points at an isolated temp dir so no user state is touched.
#
# Note: manul.sh defines its own run() (the step runner), which shadows bats'
# `run`, so tests use the capture() helper below instead of bats' `run`.
# Sourcing manul.sh also enables `set -u`; the suite keeps it active so tests
# run under the same nounset discipline as production (issue #42).

setup() {
  MANUL_ROOT="$(cd "$BATS_TEST_DIRNAME/.." && pwd)"
  export MANUL_CONFIG_DIR="$BATS_TEST_TMPDIR/manul-config"
  mkdir -p "$MANUL_CONFIG_DIR"
  export MANUL_LIB_ONLY=1
  # shellcheck disable=SC1091
  source "$MANUL_ROOT/manul.sh"
  # Most tests exercise isolated Brew configurations rather than the
  # repository defaults from config.local.toml.
  BREW_TAPS=()
  BREW_BREWS=()
  BREW_CASKS=()
  BREW_PACKAGES=()
  # manul.sh enables `set -u`; keep it active so tests run under the same
  # nounset discipline as production (issue #42). Re-assert it explicitly in
  # case sourcing details change.
  set -u
  # add_csv, expand_brew_alias, and should_run are defined after the
  # MANUL_LIB_ONLY guard (they
  # belong to arg parsing / the run phase), so sourcing doesn't load them.
  # Extract just those top-level definitions and eval them here.
  eval "$(sed -n '/^add_csv() {/,/^}/p' "$MANUL_ROOT/manul.sh")"
  eval "$(sed -n '/^expand_brew_alias() {/,/^}/p' "$MANUL_ROOT/manul.sh")"
  eval "$(sed -n '/^should_run() {/,/^}/p' "$MANUL_ROOT/manul.sh")"
}

# Bats-`run` replacement (see note above): sets $status and $output.
capture() {
  status=0
  output=$("$@" 2>&1) || status=$?
}

# ---------- validate_project_config ----------

@test "validate_project_config accepts literal assignments" {
  local conf="$BATS_TEST_TMPDIR/good.conf"
  cat > "$conf" <<'EOF'
# comment
SKILL_GROUPS=(base kmp)
EXTRA_SKILLS+=("gh:owner/repo|skills/foo" android:bar)
TARGETS=(claude-code)  # trailing comment
EOF
  capture validate_project_config "$conf"
  [ "$status" -eq 0 ]
}

@test "validate_project_config rejects command substitution" {
  local conf="$BATS_TEST_TMPDIR/bad-subst.conf"
  echo 'SKILL_GROUPS=($(rm -rf /))' > "$conf"
  capture validate_project_config "$conf"
  [ "$status" -eq 1 ]
  [[ "$output" == *"REFUSING"* ]]
}

@test "validate_project_config rejects backticks and plain commands" {
  local conf="$BATS_TEST_TMPDIR/bad-cmd.conf"
  echo 'EXTRA_SKILLS=(`whoami`); touch /tmp/pwned' > "$conf"
  capture validate_project_config "$conf"
  [ "$status" -eq 1 ]
}

# ---------- registry helpers ----------

@test "registry_add + registry_list roundtrip, add is idempotent" {
  local proj="$BATS_TEST_TMPDIR/proj-a"
  mkdir -p "$proj"
  registry_add "$proj"
  registry_add "$proj"   # duplicate must not create a second entry
  capture registry_list
  [ "$status" -eq 0 ]
  [ "$output" = "$proj" ]
}

@test "registry_remove removes only the given path" {
  local a="$BATS_TEST_TMPDIR/proj-a" b="$BATS_TEST_TMPDIR/proj-b"
  mkdir -p "$a" "$b"
  registry_add "$a"
  registry_add "$b"
  registry_remove "$a"
  capture registry_list
  [ "$status" -eq 0 ]
  [ "$output" = "$b" ]
}

# ---------- dry-run auto-registration (issue #31) ----------
# These run the real script (MANUL_LIB_ONLY=0) from inside a project dir.
# `--only macos --skip macos` filters out every step, so the run exercises
# only the top-level auto-registration block.

@test "--dry-run does not auto-register the surrounding project" {
  local proj="$BATS_TEST_TMPDIR/proj-dry"
  mkdir -p "$proj"
  touch "$proj/$PROJECT_CONF_NAME"
  status=0
  output=$(cd "$proj" && MANUL_LIB_ONLY=0 bash "$MANUL_ROOT/manul.sh" \
    --dry-run --only macos --skip macos 2>&1) || status=$?
  [ "$status" -eq 0 ]
  [[ "$output" == *"would register project: $proj"* ]]
  [ ! -e "$REGISTRY_FILE" ]
}

@test "real run auto-registers the surrounding project" {
  local proj="$BATS_TEST_TMPDIR/proj-real"
  mkdir -p "$proj"
  touch "$proj/$PROJECT_CONF_NAME"
  status=0
  output=$(cd "$proj" && MANUL_LIB_ONLY=0 bash "$MANUL_ROOT/manul.sh" \
    --only macos --skip macos 2>&1) || status=$?
  [ "$status" -eq 0 ]
  [[ "$output" == *"registered project for skill updates: $proj"* ]]
  grep -qxF -- "$proj" "$REGISTRY_FILE"
}

# ---------- run() / run_if_changed() failure tracking ----------

@test "run sets FAILED=1 when the command fails" {
  FAILED=0
  # `|| true` keeps bats' errexit from aborting inside run() at the failing command
  run "failing step" false >/dev/null || true
  [ "$FAILED" -eq 1 ]
  [ "$LAST_RUN_STATUS" -eq 1 ]
}

@test "run keeps FAILED=0 when the command succeeds" {
  FAILED=0
  run "passing step" true >/dev/null
  [ "$FAILED" -eq 0 ]
}

@test "run_if_changed sets FAILED=1 when the command fails" {
  FAILED=0
  run_if_changed "failing step" "$BATS_TEST_TMPDIR" false >/dev/null || true
  [ "$FAILED" -eq 1 ]
}

# ---------- resolve_skills ----------

@test "resolve_skills expands a known group into prefixed arrays" {
  resolve_skills base
  [ "${#RESOLVED_GH_SKILLS[@]}" -gt 0 ]
  [[ "${RESOLVED_GH_SKILLS[0]}" == *"|"* ]]        # "REPO|SKILL_PATH" shape
  [[ "${RESOLVED_GH_SKILLS[0]}" != gh:* ]]         # prefix stripped
}

@test "resolve_skills fails on an unknown group" {
  capture resolve_skills no_such_group
  [ "$status" -eq 1 ]
  [[ "$output" == *"unknown skill group"* ]]
}

@test "resolve_skills dedupes extra entries after --" {
  resolve_skills -- "android:foo" "android:foo" "gh:owner/repo|skills/x"
  [ "${#RESOLVED_ANDROID_SKILLS[@]}" -eq 1 ]
  [ "${RESOLVED_ANDROID_SKILLS[0]}" = "foo" ]
  [ "${RESOLVED_GH_SKILLS[0]}" = "owner/repo|skills/x" ]
}

@test "resolve_skills skips flag-shaped gh: entries (argument injection)" {
  resolve_skills -- "gh:-x|--dir" "gh:owner/repo|-rf" 2>/dev/null
  [ "${#RESOLVED_GH_SKILLS[@]}" -eq 0 ]
  capture resolve_skills -- "gh:-x|--dir"
  [ "$status" -eq 0 ]
  [[ "$output" == *"malformed gh: skill entry"* ]]
}

@test "resolve_skills skips gh: entries whose repo is not owner/repo" {
  resolve_skills -- "gh:not-a-repo|skills/x" "gh:owner/repo/extra|skills/x" \
    "gh:owner/repo" 2>/dev/null
  [ "${#RESOLVED_GH_SKILLS[@]}" -eq 0 ]
}

@test "resolve_skills skips flag-shaped android: entries (argument injection)" {
  resolve_skills -- "android:-rf" 2>/dev/null
  [ "${#RESOLVED_ANDROID_SKILLS[@]}" -eq 0 ]
  capture resolve_skills -- "android:-rf"
  [ "$status" -eq 0 ]
  [[ "$output" == *"malformed android: skill entry"* ]]
}

@test "resolve_skills keeps valid entries while skipping malformed ones" {
  resolve_skills -- "gh:-x|--dir" "gh:owner/repo|skills/x" \
    "android:-rf" "android:foo" 2>/dev/null
  [ "${#RESOLVED_GH_SKILLS[@]}" -eq 1 ]
  [ "${RESOLVED_GH_SKILLS[0]}" = "owner/repo|skills/x" ]
  [ "${#RESOLVED_ANDROID_SKILLS[@]}" -eq 1 ]
  [ "${RESOLVED_ANDROID_SKILLS[0]}" = "foo" ]
}

# ---------- skills.sh grouping/agent helpers ----------

@test "gh_skill_repos lists unique repos in first-seen order" {
  RESOLVED_GH_SKILLS=("a/b|skills/x" "c/d|skills/y" "a/b|skills/z")
  gh_skill_repos
  [ "${#SKILL_REPOS[@]}" -eq 2 ]
  [ "${SKILL_REPOS[0]}" = "a/b" ]
  [ "${SKILL_REPOS[1]}" = "c/d" ]
}

@test "gh_skill_names returns path basenames for one repo" {
  RESOLVED_GH_SKILLS=("a/b|skills/x" "c/d|skills/y" "a/b|nested/path/z")
  gh_skill_names "a/b"
  [ "${#SKILL_NAMES[@]}" -eq 2 ]
  [ "${SKILL_NAMES[0]}" = "x" ]
  [ "${SKILL_NAMES[1]}" = "z" ]
}

@test "gh_skill_repos handles an empty resolved list" {
  RESOLVED_GH_SKILLS=()
  gh_skill_repos
  [ "${#SKILL_REPOS[@]}" -eq 0 ]
}

@test "skills_agents maps common/agents to universal and dedupes" {
  skills_agents claude-code antigravity common agents
  [ "${#SKILLS_AGENTS[@]}" -eq 3 ]
  [ "${SKILLS_AGENTS[0]}" = "claude-code" ]
  [ "${SKILLS_AGENTS[1]}" = "antigravity" ]
  [ "${SKILLS_AGENTS[2]}" = "universal" ]
}

# ---------- should_run ----------
# Precedence: --only restricts to the listed steps; --skip removes steps;
# SKIP_STEPS (config) removes steps only when nothing was explicitly
# requested — an --only match beats a config-level skip.

@test "should_run with --only alone runs only the listed steps" {
  ONLY=(brew) SKIP_LIST=() SKIP_STEPS=()
  should_run brew
  ! should_run gh
}

@test "should_run with --skip alone runs everything except the skipped step" {
  ONLY=() SKIP_LIST=(brew) SKIP_STEPS=()
  ! should_run brew
  should_run gh
}

@test "should_run honors SKIP_STEPS from config when nothing is requested" {
  ONLY=() SKIP_LIST=() SKIP_STEPS=(cleanup)
  ! should_run cleanup
  should_run brew
}

@test "should_run: explicit --only request beats config SKIP_STEPS" {
  ONLY=(cleanup) SKIP_LIST=() SKIP_STEPS=(cleanup)
  should_run cleanup
}

@test "should_run: --skip still wins over --only for the same step" {
  ONLY=(brew) SKIP_LIST=(brew) SKIP_STEPS=()
  ! should_run brew
}

@test "default selection runs only normal Homebrew maintenance steps" {
  ONLY=() SKIP_LIST=()
  should_run brew-update
  should_run brew-upgrade
  ! should_run brew-casks
  ! should_run brew-cleanup
  ! should_run brew-doctor
}

@test "each Homebrew maintenance step can be selected independently" {
  local id candidate
  SKIP_LIST=()
  SKIP_STEPS=(brew-casks brew-cleanup brew-doctor)
  for id in brew-update brew-upgrade brew-casks brew-cleanup brew-doctor; do
    ONLY=("$id")
    for candidate in brew-update brew-upgrade brew-casks brew-cleanup brew-doctor; do
      if [[ "$candidate" == "$id" ]]; then
        should_run "$candidate"
      else
        ! should_run "$candidate"
      fi
    done
  done
}

@test "legacy brew alias expands to four maintenance steps but not doctor" {
  BREW_ALIAS_STEPS=(brew-update brew-upgrade brew-casks brew-cleanup)
  BREW_ALIAS_USED=0
  expand_brew_alias brew
  [ "$BREW_ALIAS_USED" -eq 1 ]
  [ "${EXPANDED_IDS[*]}" = "brew-update brew-upgrade brew-casks brew-cleanup" ]
  [[ " ${EXPANDED_IDS[*]} " != *" brew-doctor "* ]]
}

@test "legacy brew alias expansion preserves skip precedence" {
  BREW_ALIAS_STEPS=(brew-update brew-upgrade brew-casks brew-cleanup)
  BREW_ALIAS_USED=0
  expand_brew_alias brew
  ONLY=(${EXPANDED_IDS[@]+"${EXPANDED_IDS[@]}"})
  expand_brew_alias brew
  SKIP_LIST=(${EXPANDED_IDS[@]+"${EXPANDED_IDS[@]}"})
  SKIP_STEPS=()
  ! should_run brew-update
  ! should_run brew-upgrade
  ! should_run brew-casks
  ! should_run brew-cleanup
}

@test "positional legacy brew alias runs all four compatibility steps" {
  capture env MANUL_LIB_ONLY=0 NO_COLOR=1 MANUL_CONFIG_DIR="$MANUL_CONFIG_DIR" \
    bash "$MANUL_ROOT/manul.sh" --dry-run brew
  [ "$status" -eq 0 ]
  [[ "$output" == *"'brew' is deprecated"* ]]
  [[ "$output" == *"Homebrew: refresh metadata"*"Homebrew: upgrade formulae"* ]]
  [[ "$output" == *"Homebrew: upgrade casks"*"Homebrew: remove all cached downloads"* ]]
  [[ "$output" != *"Homebrew: run diagnostic checks"* ]]
}

@test "--only legacy brew alias runs all four compatibility steps" {
  capture env MANUL_LIB_ONLY=0 NO_COLOR=1 MANUL_CONFIG_DIR="$MANUL_CONFIG_DIR" \
    bash "$MANUL_ROOT/manul.sh" --dry-run --only brew
  [ "$status" -eq 0 ]
  [[ "$output" == *"'brew' is deprecated"* ]]
  [[ "$output" == *"Homebrew: refresh metadata"*"Homebrew: upgrade formulae"* ]]
  [[ "$output" == *"Homebrew: upgrade casks"*"Homebrew: remove all cached downloads"* ]]
  [[ "$output" != *"Homebrew: run diagnostic checks"* ]]
}

@test "--skip legacy brew alias skips all four compatibility steps" {
  capture env MANUL_LIB_ONLY=0 NO_COLOR=1 MANUL_CONFIG_DIR="$MANUL_CONFIG_DIR" \
    bash "$MANUL_ROOT/manul.sh" --dry-run \
      --only brew-update,brew-upgrade,brew-casks,brew-cleanup --skip brew
  [ "$status" -eq 0 ]
  [[ "$output" == *"'brew' is deprecated"* ]]
  [[ "$output" == *"no steps ran"* ]]
  [[ "$output" != *"Homebrew: refresh metadata"* ]]
  [[ "$output" != *"Homebrew: upgrade formulae"* ]]
  [[ "$output" != *"Homebrew: upgrade casks"* ]]
  [[ "$output" != *"Homebrew: remove all cached downloads"* ]]
}

# ---------- load_project_config ----------

@test "load_project_config: TARGETS in conf replaces the default" {
  local proj="$BATS_TEST_TMPDIR/proj-targets"
  mkdir -p "$proj"
  printf 'TARGETS=(agents)\n' > "$proj/$PROJECT_CONF_NAME"
  load_project_config "$proj"
  [ "${#PROJ_TARGETS[@]}" -eq 1 ]
  [ "${PROJ_TARGETS[0]}" = "agents" ]
}

@test "load_project_config: without TARGETS the default is kept" {
  local proj="$BATS_TEST_TMPDIR/proj-default"
  mkdir -p "$proj"
  printf 'SKILL_GROUPS=(base)\nEXTRA_SKILLS=(android:foo)\n' > "$proj/$PROJECT_CONF_NAME"
  load_project_config "$proj"
  [ "${PROJ_GROUPS[*]}" = "base" ]
  [ "${PROJ_SKILLS[*]}" = "android:foo" ]
  [ "${PROJ_TARGETS[*]}" = "${DEFAULT_PROJECT_TARGETS[*]}" ]
}

@test "load_project_config: invalid conf is refused with status 1" {
  local proj="$BATS_TEST_TMPDIR/proj-bad"
  mkdir -p "$proj"
  echo 'TARGETS=($(rm -rf /))' > "$proj/$PROJECT_CONF_NAME"
  capture load_project_config "$proj"
  [ "$status" -eq 1 ]
  [[ "$output" == *"REFUSING"* ]]
}

@test "load_project_config: missing conf returns 1" {
  local proj="$BATS_TEST_TMPDIR/proj-none"
  mkdir -p "$proj"
  capture load_project_config "$proj"
  [ "$status" -eq 1 ]
}

# ---------- find_project_root ----------

@test "find_project_root finds the root from a nested directory" {
  local proj="$BATS_TEST_TMPDIR/fpr-proj"
  mkdir -p "$proj/a/b"
  touch "$proj/$PROJECT_CONF_NAME"
  capture find_project_root "$proj/a/b"
  [ "$status" -eq 0 ]
  [ "$output" = "$proj" ]
}

@test "find_project_root stops at \$HOME and does not ascend past it" {
  local root="$BATS_TEST_TMPDIR/fpr-home"
  mkdir -p "$root/home/sub"
  touch "$root/$PROJECT_CONF_NAME"   # conf above the fake HOME: must NOT be found
  status=0
  output=$(HOME="$root/home" find_project_root "$root/home/sub" 2>&1) || status=$?
  [ "$status" -eq 1 ]
  [ -z "$output" ]
  # Control: without the HOME boundary the same walk finds the conf.
  capture find_project_root "$root/home/sub"
  [ "$status" -eq 0 ]
  [ "$output" = "$root" ]
}

@test "find_project_root stops at / instead of looping" {
  capture find_project_root "/"
  [ "$status" -eq 1 ]
}

# ---------- add_csv ----------

@test "add_csv splits a multi-value csv into array items" {
  CSV_OUT=()
  add_csv CSV_OUT "brew,gh,cleanup"
  [ "${#CSV_OUT[@]}" -eq 3 ]
  [ "${CSV_OUT[0]}" = "brew" ]
  [ "${CSV_OUT[1]}" = "gh" ]
  [ "${CSV_OUT[2]}" = "cleanup" ]
}

@test "add_csv appends a single value and preserves existing items" {
  CSV_OUT=(existing)
  add_csv CSV_OUT "brew"
  [ "${CSV_OUT[*]}" = "existing brew" ]
}

@test "add_csv drops empty segments" {
  CSV_OUT=()
  add_csv CSV_OUT "a,,b,"
  [ "${CSV_OUT[*]}" = "a b" ]
  add_csv CSV_OUT ""
  [ "${#CSV_OUT[@]}" -eq 2 ]
}

# ---------- color gating (#37) ----------
# Colors must only be emitted when stdout is a tty and NO_COLOR is unset.
# These run manul.sh as a child process (MANUL_LIB_ONLY=0 so the guard in
# setup() doesn't short-circuit it); --list prints and exits without running
# any steps. The tty cases use script(1) to allocate a pseudo-terminal.

@test "piped --list output contains no ANSI escape sequences" {
  status=0
  output=$(env -u NO_COLOR MANUL_LIB_ONLY=0 bash "$MANUL_ROOT/manul.sh" --list 2>&1) || status=$?
  [ "$status" -eq 0 ]
  [[ "$output" != *$'\033'* ]]
}

@test "--list exposes brew-install as an independently selectable step" {
  capture env MANUL_LIB_ONLY=0 NO_COLOR=1 MANUL_CONFIG_DIR="$MANUL_CONFIG_DIR" \
    bash "$MANUL_ROOT/manul.sh" --list
  [ "$status" -eq 0 ]
  [[ "$output" == *"brew-install"*"Homebrew: install configured taps, formulae, and casks"* ]]
}

@test "--list exposes split Homebrew maintenance and diagnostic steps" {
  capture env MANUL_LIB_ONLY=0 NO_COLOR=1 MANUL_CONFIG_DIR="$MANUL_CONFIG_DIR" \
    bash "$MANUL_ROOT/manul.sh" --list
  [ "$status" -eq 0 ]
  [[ "$output" == *"brew-update"*"brew-upgrade"*"brew-casks"*"brew-cleanup"*"brew-doctor"* ]]
}

@test "NO_COLOR=1 suppresses ANSI escape sequences even on a tty" {
  [ "$(uname)" = "Darwin" ] || skip "uses BSD script(1) syntax"
  output=$(NO_COLOR=1 MANUL_LIB_ONLY=0 script -q /dev/null bash "$MANUL_ROOT/manul.sh" --list 2>&1) || true
  [[ "$output" != *$'\033'* ]]
}

@test "colors are emitted on a tty when NO_COLOR is unset" {
  [ "$(uname)" = "Darwin" ] || skip "uses BSD script(1) syntax"
  output=$(env -u NO_COLOR MANUL_LIB_ONLY=0 script -q /dev/null bash "$MANUL_ROOT/manul.sh" --list 2>&1) || true
  [[ "$output" == *$'\033'* ]]
}

# ---------- project remove (issue #39) ----------
# Registry entries are stored as physical absolute paths, so the tests use a
# symlink-free tmp root ($BATS_TEST_TMPDIR resolved with cd -P).

@test "registry_remove returns 1 when the path is not registered" {
  local proj="$BATS_TEST_TMPDIR/proj-known"
  mkdir -p "$proj"
  registry_add "$proj"
  capture registry_remove "$BATS_TEST_TMPDIR/never-added"
  [ "$status" -eq 1 ]
  capture registry_list
  [ "$output" = "$proj" ]   # existing entry untouched
}

@test "project remove works when the registered directory no longer exists" {
  local tmp proj
  tmp=$(cd -P "$BATS_TEST_TMPDIR" && pwd)
  proj="$tmp/proj-gone"
  mkdir -p "$proj"
  registry_add "$proj"
  rmdir "$proj"
  capture cmd_project remove "$proj"
  [ "$status" -eq 0 ]
  [[ "$output" == *"removed: $proj"* ]]
  ! grep -qsxF -- "$proj" "$REGISTRY_FILE"
}

@test "project remove resolves a relative path to a missing directory" {
  local tmp proj
  tmp=$(cd -P "$BATS_TEST_TMPDIR" && pwd)
  proj="$tmp/proj-rel"
  mkdir -p "$proj"
  registry_add "$proj"
  rmdir "$proj"
  status=0
  output=$(cd "$tmp" && cmd_project remove "proj-rel" 2>&1) || status=$?
  [ "$status" -eq 0 ]
  [[ "$output" == *"removed: $proj"* ]]
  ! grep -qsxF -- "$proj" "$REGISTRY_FILE"
}

@test "project remove resolves a relative path to an existing directory" {
  local tmp proj
  tmp=$(cd -P "$BATS_TEST_TMPDIR" && pwd)
  proj="$tmp/proj-rel-live"
  mkdir -p "$proj"
  registry_add "$proj"
  status=0
  output=$(cd "$tmp" && cmd_project remove "proj-rel-live" 2>&1) || status=$?
  [ "$status" -eq 0 ]
  [[ "$output" == *"removed: $proj"* ]]
  ! grep -qsxF -- "$proj" "$REGISTRY_FILE"
}

@test "project remove reports unregistered paths on stderr and fails" {
  capture cmd_project remove "$BATS_TEST_TMPDIR/never-added"
  [ "$status" -eq 1 ]
  [[ "$output" == *"not registered:"* ]]
  [[ "$output" != *"removed:"* ]]
}

# ---------- summary tally (issue #44) ----------
# summary_tally is defined after the MANUL_LIB_ONLY guard (it belongs to the
# summary phase), so extract and eval it the same way setup() does for add_csv.

@test "summary_tally counts ok, failed and skipped results by symbol" {
  eval "$(sed -n '/^summary_tally() {/,/^}/p' "$MANUL_ROOT/manul.sh")"
  RESULTS=(
    "✓ brew (12s)"
    "✓ flutter (47s)"
    "✗ sdk (3s)"
    "⊘ rust (skipped: rustup not installed)"
    "➜ pipx (dry-run)"
  )
  capture summary_tally
  [ "$status" -eq 0 ]
  [ "$output" = "  2 ok · 1 failed · 1 skipped" ]
}

@test "summary_tally handles an empty RESULTS array under set -u" {
  eval "$(sed -n '/^summary_tally() {/,/^}/p' "$MANUL_ROOT/manul.sh")"
  RESULTS=()
  capture summary_tally
  [ "$status" -eq 0 ]
  [ "$output" = "  0 ok · 0 failed · 0 skipped" ]
}

# ---------- installer checksum pinning (issue #45) ----------
# _verify_sha is exercised directly: it takes a label and a staged temp file
# and consults MANUL_PIN_SHA256 ("label|sha256" entries). Unset/empty config
# must allow everything (opt-in, no behavior change by default).

@test "_verify_sha allows when MANUL_PIN_SHA256 is unset (set -u safe)" {
  unset MANUL_PIN_SHA256 || true
  local tmp="$BATS_TEST_TMPDIR/installer.sh"
  echo 'echo hi' > "$tmp"
  capture _verify_sha sdkman "$tmp"
  [ "$status" -eq 0 ]
  [ -z "$output" ]
}

@test "_verify_sha allows when MANUL_PIN_SHA256 is empty" {
  MANUL_PIN_SHA256=()
  local tmp="$BATS_TEST_TMPDIR/installer.sh"
  echo 'echo hi' > "$tmp"
  capture _verify_sha android "$tmp"
  [ "$status" -eq 0 ]
}

@test "_verify_sha allows when no pin matches the label" {
  MANUL_PIN_SHA256=("android|0000000000000000000000000000000000000000000000000000000000000000")
  local tmp="$BATS_TEST_TMPDIR/installer.sh"
  echo 'echo hi' > "$tmp"
  capture _verify_sha sdkman "$tmp"
  [ "$status" -eq 0 ]
}

@test "_verify_sha accepts a matching pinned checksum" {
  local tmp="$BATS_TEST_TMPDIR/installer.sh"
  echo 'echo hi' > "$tmp"
  local sha
  sha=$(shasum -a 256 "$tmp" | cut -d' ' -f1)
  MANUL_PIN_SHA256=("gen-ai|$sha")
  capture _verify_sha gen-ai "$tmp"
  [ "$status" -eq 0 ]
}

@test "_verify_sha rejects a mismatching pinned checksum" {
  local tmp="$BATS_TEST_TMPDIR/installer.sh"
  echo 'echo hi' > "$tmp"
  MANUL_PIN_SHA256=("sdkman|deadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeef")
  capture _verify_sha sdkman "$tmp"
  [ "$status" -eq 1 ]
  [[ "$output" == *"sdkman installer checksum mismatch"* ]]
  [[ "$output" == *"expected deadbeef"* ]]
}

@test "_verify_sha uses the first matching pin among multiple entries" {
  local tmp="$BATS_TEST_TMPDIR/installer.sh"
  echo 'echo hi' > "$tmp"
  local sha
  sha=$(shasum -a 256 "$tmp" | cut -d' ' -f1)
  MANUL_PIN_SHA256=("android|1111111111111111111111111111111111111111111111111111111111111111" "gen-ai|$sha")
  capture _verify_sha gen-ai "$tmp"
  [ "$status" -eq 0 ]
  MANUL_PIN_SHA256=("gen-ai|1111111111111111111111111111111111111111111111111111111111111111" "gen-ai|$sha")
  capture _verify_sha gen-ai "$tmp"
  [ "$status" -eq 1 ]
}

# ---------- project refresh (issue #43) ----------
# refresh_project is exercised through cmd_project with confs that resolve to
# zero skills (or fail validation), so no gh/android installs are attempted.

@test "project refresh errors on a nonexistent path" {
  capture cmd_project refresh "$BATS_TEST_TMPDIR/no-such-dir"
  [ "$status" -eq 1 ]
  [[ "$output" == *"no such directory"* ]]
}

@test "project refresh fails when no .manul.conf is found" {
  local dir="$BATS_TEST_TMPDIR/refresh-nowhere"
  mkdir -p "$dir"
  # Pin HOME to the directory itself so find_project_root cannot ascend into
  # a real project above the test tmpdir.
  status=0
  output=$(HOME="$dir" cmd_project refresh "$dir" 2>&1) || status=$?
  [ "$status" -eq 1 ]
  [[ "$output" == *"no $PROJECT_CONF_NAME found"* ]]
}

@test "project refresh defaults to the surrounding project from a nested dir" {
  local proj="$BATS_TEST_TMPDIR/refresh-proj"
  mkdir -p "$proj/a/b"
  echo 'SKILL_GROUPS=()' > "$proj/$PROJECT_CONF_NAME"
  status=0
  output=$(cd "$proj/a/b" && cmd_project refresh 2>&1) || status=$?
  [ "$status" -eq 0 ]
}

@test "project refresh reports an unknown skill group and fails" {
  local proj="$BATS_TEST_TMPDIR/refresh-badgroup"
  mkdir -p "$proj"
  echo 'SKILL_GROUPS=(no_such_group)' > "$proj/$PROJECT_CONF_NAME"
  capture cmd_project refresh "$proj"
  [ "$status" -eq 1 ]
  [[ "$output" == *"unknown skill group"* ]]
}

@test "project refresh fails on an invalid conf" {
  local proj="$BATS_TEST_TMPDIR/refresh-badconf"
  mkdir -p "$proj"
  echo 'SKILL_GROUPS=($(whoami))' > "$proj/$PROJECT_CONF_NAME"
  capture cmd_project refresh "$proj"
  [ "$status" -eq 1 ]
  [[ "$output" == *"failed to read $PROJECT_CONF_NAME"* ]]
}

@test "project refresh touches only the given project" {
  local a="$BATS_TEST_TMPDIR/refresh-only-a" b="$BATS_TEST_TMPDIR/refresh-only-b"
  mkdir -p "$a" "$b"
  echo 'SKILL_GROUPS=()' > "$a/$PROJECT_CONF_NAME"
  echo 'SKILL_GROUPS=(no_such_group)' > "$b/$PROJECT_CONF_NAME"
  registry_add "$a"
  registry_add "$b"
  capture cmd_project refresh "$a"
  [ "$status" -eq 0 ]
  # Project b is registered but must not be processed (its bad group would
  # print a skip line naming it).
  [[ "$output" != *"refresh-only-b"* ]]
}

# ---------- load_user_config_toml ----------

@test "load_user_config_toml overrides scalars and expands leading ~" {
  local conf="$BATS_TEST_TMPDIR/config.toml"
  cat > "$conf" <<'EOF'
# full-line comment
source_repo = "me/tools"  # trailing comment
flutter_dir = "~/sdk/flutter"
EOF
  load_user_config_toml "$conf"
  [ "$SOURCE_REPO" = "me/tools" ]
  [ "$FLUTTER_DIR" = "$HOME/sdk/flutter" ]
}

@test "load_user_config_toml keeps # inside quoted strings" {
  local conf="$BATS_TEST_TMPDIR/config.toml"
  echo 'agents_path = "a#b" # comment' > "$conf"
  load_user_config_toml "$conf"
  [ "$AGENTS_PATH" = "a#b" ]
}

@test "load_user_config_toml replaces arrays" {
  local conf="$BATS_TEST_TMPDIR/config.toml"
  echo 'skip_steps = ["macos", "cleanup"]' > "$conf"
  load_user_config_toml "$conf"
  [ "${#SKIP_STEPS[@]}" -eq 2 ]
  [ "${SKIP_STEPS[0]}" = "macos" ]
  [ "${SKIP_STEPS[1]}" = "cleanup" ]
}

@test "load_user_config_toml parses multi-line arrays with comments" {
  local conf="$BATS_TEST_TMPDIR/config.toml"
  cat > "$conf" <<'EOF'
enabled_groups = [
  "base",   # keep the core set
  "kmp",
]
EOF
  load_user_config_toml "$conf"
  [ "${#ENABLED_GROUPS[@]}" -eq 2 ]
  [ "${ENABLED_GROUPS[0]}" = "base" ]
  [ "${ENABLED_GROUPS[1]}" = "kmp" ]
}

@test "load_user_config_toml accepts empty arrays" {
  local conf="$BATS_TEST_TMPDIR/config.toml"
  echo 'extra_skills = []' > "$conf"
  load_user_config_toml "$conf"
  [ "${#EXTRA_SKILLS[@]}" -eq 0 ]
}

@test "load_user_config_toml parses typed brew lists" {
  local conf="$BATS_TEST_TMPDIR/config.toml"
  cat > "$conf" <<'EOF'
[brew]
taps = ["tw93/tap"]
brews = [
  "jq",
  "ffmpeg",
]
casks = ["visual-studio-code", "docker"]
EOF
  load_user_config_toml "$conf"
  [ "${BREW_TAPS[*]}" = "tw93/tap" ]
  [ "${BREW_BREWS[*]}" = "jq ffmpeg" ]
  [ "${BREW_CASKS[*]}" = "visual-studio-code docker" ]
}

@test "load_user_config_toml accepts empty typed brew lists" {
  local conf="$BATS_TEST_TMPDIR/config.toml"
  printf '[brew]\ntaps = []\nbrews = []\ncasks = []\n' > "$conf"
  load_user_config_toml "$conf"
  [ "${#BREW_TAPS[@]}" -eq 0 ]
  [ "${#BREW_BREWS[@]}" -eq 0 ]
  [ "${#BREW_CASKS[@]}" -eq 0 ]
}

@test "load_user_config_toml accepts formulas as a brews alias" {
  local conf="$BATS_TEST_TMPDIR/config.toml"
  printf '[brew]\nformulas = ["jq"]\ncasks = ["docker"]\n' > "$conf"
  load_user_config_toml "$conf"
  [ "${BREW_BREWS[*]}" = "jq" ]
  [ "${BREW_CASKS[*]}" = "docker" ]
}

@test "load_user_config_toml accepts the legacy unified package list" {
  local conf="$BATS_TEST_TMPDIR/config.toml"
  printf '[brew]\npackages = ["jq", "docker"]\n' > "$conf"
  load_user_config_toml "$conf"
  [ "${BREW_PACKAGES[*]}" = "jq docker" ]
}

@test "legacy brew packages override typed defaults from a lower config layer" {
  local conf="$BATS_TEST_TMPDIR/config.toml"
  BREW_TAPS=(tw93/tap)
  BREW_BREWS=(jq)
  BREW_CASKS=(docker)
  printf '[brew]\npackages = ["ffmpeg"]\n' > "$conf"

  load_user_config_toml "$conf"

  [ "${#BREW_TAPS[@]}" -eq 0 ]
  [ "${#BREW_BREWS[@]}" -eq 0 ]
  [ "${#BREW_CASKS[@]}" -eq 0 ]
  [ "${BREW_PACKAGES[*]}" = "ffmpeg" ]
}

@test "load_user_config_toml recovers root keys placed after brew" {
  local conf="$BATS_TEST_TMPDIR/config.toml"
  cat > "$conf" <<'EOF'
[brew]
brews = ["jq"]

skill_targets = ["common"]
enabled_groups = ["base"]

[skill_groups]
web = ["gh:owner/repo|skills/web"]
EOF
  load_user_config_toml "$conf"
  [ "${BREW_BREWS[*]}" = "jq" ]
  [ "${SKILL_TARGETS[*]}" = "common" ]
  [ "${ENABLED_GROUPS[*]}" = "base" ]
  [ "${SKILL_GROUP_web[*]}" = "gh:owner/repo|skills/web" ]
}

@test "load_user_config_toml rejects unknown brew keys" {
  local conf="$BATS_TEST_TMPDIR/config.toml"
  printf '[brew]\napps = ["docker"]\n' > "$conf"
  capture load_user_config_toml "$conf"
  [ "$status" -eq 1 ]
  [[ "$output" == *"unknown key 'apps' in [brew]"* ]]
}

@test "load_user_config_toml rejects scalar brew lists" {
  local conf="$BATS_TEST_TMPDIR/config.toml"
  printf '[brew]\nbrews = "jq"\n' > "$conf"
  capture load_user_config_toml "$conf"
  [ "$status" -eq 1 ]
  [[ "$output" == *"'brews' expects an array"* ]]
}

@test "load_user_config_toml rejects unsafe brew package names" {
  local conf="$BATS_TEST_TMPDIR/config.toml"
  printf '[brew]\nbrews = ["--formula"]\n' > "$conf"
  capture load_user_config_toml "$conf"
  [ "$status" -eq 1 ]
  [[ "$output" == *"invalid Homebrew package name '--formula'"* ]]
}

@test "load_user_config_toml defines and registers a new skill group" {
  local conf="$BATS_TEST_TMPDIR/config.toml"
  cat > "$conf" <<'EOF'
[skill_groups]
web = ["gh:owner/repo|skills/react-skill"]
EOF
  load_user_config_toml "$conf"
  [ "${SKILL_GROUP_web[0]}" = "gh:owner/repo|skills/react-skill" ]
  local gid found=0
  for gid in "${GROUP_IDS[@]}"; do
    [ "$gid" = "web" ] && found=$((found + 1))
  done
  [ "$found" -eq 1 ]
}

@test "load_user_config_toml overrides a built-in group without duplicating its id" {
  local conf="$BATS_TEST_TMPDIR/config.toml"
  cat > "$conf" <<'EOF'
[skill_groups]
base = ["gh:owner/repo|skills/only-this"]
EOF
  local before="${#GROUP_IDS[@]}"
  load_user_config_toml "$conf"
  [ "${#GROUP_IDS[@]}" -eq "$before" ]
  [ "${#SKILL_GROUP_base[@]}" -eq 1 ]
  [ "${SKILL_GROUP_base[0]}" = "gh:owner/repo|skills/only-this" ]
}

@test "load_user_config_toml skill_groups_extra appends to a group" {
  local conf="$BATS_TEST_TMPDIR/config.toml"
  cat > "$conf" <<'EOF'
[skill_groups_extra]
base = ["gh:owner/repo|skills/added"]
EOF
  local before="${#SKILL_GROUP_base[@]}"
  load_user_config_toml "$conf"
  [ "${#SKILL_GROUP_base[@]}" -eq $((before + 1)) ]
  [ "${SKILL_GROUP_base[$before]}" = "gh:owner/repo|skills/added" ]
}

@test "load_user_config_toml rejects unknown keys" {
  local conf="$BATS_TEST_TMPDIR/config.toml"
  echo 'skip_stepz = ["macos"]' > "$conf"
  capture load_user_config_toml "$conf"
  [ "$status" -eq 1 ]
  [[ "$output" == *"unknown key 'skip_stepz'"* ]]
}

@test "load_user_config_toml rejects unknown sections" {
  local conf="$BATS_TEST_TMPDIR/config.toml"
  printf '[steps]\n' > "$conf"
  capture load_user_config_toml "$conf"
  [ "$status" -eq 1 ]
  [[ "$output" == *"unknown section [steps]"* ]]
}

@test "load_user_config_toml rejects unquoted values" {
  local conf="$BATS_TEST_TMPDIR/config.toml"
  echo 'source_repo = me/tools' > "$conf"
  capture load_user_config_toml "$conf"
  [ "$status" -eq 1 ]
  [[ "$output" == *"cannot parse value of 'source_repo'"* ]]
}

@test "load_user_config_toml rejects a scalar for an array key" {
  local conf="$BATS_TEST_TMPDIR/config.toml"
  echo 'skip_steps = "macos"' > "$conf"
  capture load_user_config_toml "$conf"
  [ "$status" -eq 1 ]
  [[ "$output" == *"expects an array"* ]]
}

@test "load_user_config_toml rejects an unterminated array" {
  local conf="$BATS_TEST_TMPDIR/config.toml"
  printf 'skip_steps = [\n  "macos",\n' > "$conf"
  capture load_user_config_toml "$conf"
  [ "$status" -eq 1 ]
  [[ "$output" == *"unterminated array 'skip_steps'"* ]]
}

@test "sourcing manul.sh loads config.toml from MANUL_CONFIG_DIR" {
  echo 'source_repo = "from/toml"' > "$MANUL_CONFIG_DIR/config.toml"
  capture /bin/bash -c "MANUL_LIB_ONLY=1 MANUL_CONFIG_DIR='$MANUL_CONFIG_DIR' source '$MANUL_ROOT/manul.sh'; printf %s \"\$SOURCE_REPO\""
  [ "$status" -eq 0 ]
  [ "$output" = "from/toml" ]
}

@test "sourcing manul.sh fails on an invalid config.toml" {
  echo 'nonsense line' > "$MANUL_CONFIG_DIR/config.toml"
  capture /bin/bash -c "MANUL_LIB_ONLY=1 MANUL_CONFIG_DIR='$MANUL_CONFIG_DIR' source '$MANUL_ROOT/manul.sh'"
  [ "$status" -eq 1 ]
  [[ "$output" == *"cannot parse line"* ]]
}

@test "a legacy config.sh warns and is not sourced" {
  echo 'SOURCE_REPO="from/legacy"' > "$MANUL_CONFIG_DIR/config.sh"
  capture /bin/bash -c "MANUL_LIB_ONLY=1 MANUL_CONFIG_DIR='$MANUL_CONFIG_DIR' source '$MANUL_ROOT/manul.sh'; printf %s \"\$SOURCE_REPO\""
  [ "$status" -eq 0 ]
  [[ "$output" == *"no longer loaded"* ]]
  # the legacy value must not take effect; the built-in default stays
  [[ "$output" != *"from/legacy"* ]]
  [[ "$output" == *"jablonkai/agent-tools" ]]
}

# ---------- do_brew_install ----------

@test "do_brew_install skips installed packages and installs only missing ones" {
  local log="$BATS_TEST_TMPDIR/brew.log"
  BREW_BREWS=(jq ffmpeg)
  BREW_CASKS=(docker visual-studio-code)
  brew() {
    printf '%s\n' "$*" >> "$log"
    case "$*" in
      "list --formula jq"|"list --cask docker") return 0 ;;
      "install --formula ffmpeg"|"install --cask visual-studio-code") return 0 ;;
      *) return 1 ;;
    esac
  }

  do_brew_install >/dev/null

  grep -Fxq "list --formula jq" "$log"
  grep -Fxq "list --cask docker" "$log"
  grep -Fxq "list --formula ffmpeg" "$log"
  grep -Fxq "list --cask visual-studio-code" "$log"
  grep -Fxq "install --formula ffmpeg" "$log"
  grep -Fxq "install --cask visual-studio-code" "$log"
  ! grep -Fxq "install --formula jq" "$log"
  ! grep -Fxq "install --cask docker" "$log"
  [[ "${RESULTS[*]}" == *"brew installed: ffmpeg, visual-studio-code"* ]]
  [[ "${RESULTS[*]}" == *"brew already installed: jq, docker"* ]]
}

@test "do_brew_install installs missing taps before formulae" {
  local log="$BATS_TEST_TMPDIR/brew-taps.log"
  BREW_TAPS=(tw93/tap)
  BREW_BREWS=(mole)
  brew() {
    printf '%s\n' "$*" >> "$log"
    case "$*" in
      "tap") return 0 ;;
      "tap tw93/tap"|"install --formula mole") return 0 ;;
      *) return 1 ;;
    esac
  }

  do_brew_install >/dev/null

  [ "$(grep -n '^tap tw93/tap$' "$log" | cut -d: -f1)" -lt \
    "$(grep -n '^install --formula mole$' "$log" | cut -d: -f1)" ]
}

@test "do_brew_install reports missing Homebrew" {
  BREW_BREWS=(jq)
  have() { return 1; }
  capture do_brew_install
  [ "$status" -eq 0 ]
  [[ "$output" == *"brew install — Homebrew not installed"* ]]
}

@test "do_brew_install skips an empty package config" {
  brew() { return 0; }
  capture do_brew_install
  [ "$status" -eq 0 ]
  [[ "$output" == *"brew install — no packages configured"* ]]
}

@test "do_brew_install dry-run prints missing installs without executing them" {
  local log="$BATS_TEST_TMPDIR/brew-dry.log"
  BREW_BREWS=(jq)
  BREW_CASKS=(docker)
  DRY_RUN=1
  brew() {
    printf '%s\n' "$*" >> "$log"
    return 1
  }

  capture do_brew_install

  [ "$status" -eq 0 ]
  [[ "$output" == *"[dry-run]"*"brew install --formula jq"* ]]
  [[ "$output" == *"[dry-run]"*"brew install --cask docker"* ]]
  [ "$(grep -c '^list ' "$log")" -eq 2 ]
  ! grep -q '^install ' "$log"
}

@test "do_brew_install records a failed install and continues" {
  local log="$BATS_TEST_TMPDIR/brew-fail.log"
  BREW_BREWS=(broken jq)
  brew() {
    printf '%s\n' "$*" >> "$log"
    case "$*" in
      "list --formula "*) return 1 ;;
      "install --formula broken") return 1 ;;
      "install --formula jq") return 0 ;;
      *) return 1 ;;
    esac
  }

  capture do_brew_install

  [ "$status" -eq 0 ]
  [[ "$output" == *"✗ brew install --formula broken"* ]]
  [[ "$output" == *"✓ brew install --formula jq"* ]]
  grep -Fxq "install --formula broken" "$log"
  grep -Fxq "install --formula jq" "$log"
}

@test "do_brew_cleanup is a separate prune-all operation" {
  local log="$BATS_TEST_TMPDIR/brew-cleanup.log"
  have() { return 0; }
  brew() { printf '%s\n' "$*" >> "$log"; }
  do_brew_cleanup >/dev/null
  grep -Fxq "cleanup --prune=all" "$log"
}

@test "do_brew_update runs update before the outdated summary" {
  local log="$BATS_TEST_TMPDIR/brew-update.log"
  have() { return 0; }
  brew() { printf '%s\n' "$*" >> "$log"; }
  do_brew_update >/dev/null
  [ "$(sed -n '1p' "$log")" = "update --verbose" ]
  [ "$(sed -n '2p' "$log")" = "outdated --verbose" ]
}

@test "do_brew_update reports missing Homebrew without running commands" {
  have() { return 1; }
  capture do_brew_update
  [ "$status" -eq 0 ]
  [[ "$output" == *"brew update — Homebrew not installed"* ]]
}

@test "do_brew_upgrade uses formula-only confirmation and suppresses cleanup" {
  local log="$BATS_TEST_TMPDIR/brew-upgrade.log"
  local snapshots="$BATS_TEST_TMPDIR/brew-snapshots"
  echo 0 > "$snapshots"
  have() { return 0; }
  brew() {
    printf '%s|cleanup=%s\n' "$*" "${HOMEBREW_NO_INSTALL_CLEANUP:-}" >> "$log"
    return 0
  }
  brew_snapshot_versions() {
    local n
    n=$(cat "$snapshots")
    n=$((n + 1))
    echo "$n" > "$snapshots"
    if ((n == 1)); then printf 'formula|jq 1.0\n'; else printf 'formula|jq 1.1\n'; fi
  }
  RESULTS=()

  do_brew_upgrade >/dev/null

  grep -Fxq "upgrade --formula --yes --verbose|cleanup=1" "$log"
  [ "$(wc -l < "$log" | tr -d ' ')" -eq 1 ]
  [[ "${RESULTS[*]}" == *"brew upgraded: jq"* ]]
}

@test "do_brew_casks uses safe non-greedy flags and suppresses cleanup" {
  local log="$BATS_TEST_TMPDIR/brew-casks.log"
  have() { return 0; }
  brew() {
    printf '%s|cleanup=%s\n' "$*" "${HOMEBREW_NO_INSTALL_CLEANUP:-}" >> "$log"
    return 0
  }

  do_brew_casks >/dev/null

  grep -Fxq "upgrade --cask --yes --no-quit --verbose|cleanup=1" "$log"
  ! grep -q -- '--greedy' "$log"
}

@test "do_brew_casks reports missing Homebrew" {
  have() { return 1; }
  capture do_brew_casks
  [ "$status" -eq 0 ]
  [[ "$output" == *"brew casks — Homebrew not installed"* ]]
}

@test "do_brew_doctor runs only the diagnostic command when selected" {
  local log="$BATS_TEST_TMPDIR/brew-doctor.log"
  have() { return 0; }
  brew() { printf '%s\n' "$*" >> "$log"; }
  do_brew_doctor >/dev/null
  [ "$(cat "$log")" = "doctor" ]
}

@test "do_brew_upgrade summary lists formulae whose versions changed" {
  local snapshots="$BATS_TEST_TMPDIR/brew-snapshots"
  echo 0 > "$snapshots"
  brew() { return 0; }
  brew_snapshot_versions() {
    local n
    n=$(cat "$snapshots")
    n=$((n + 1))
    echo "$n" > "$snapshots"
    if ((n == 1)); then
      printf 'formula|jq 1.0\n'
    else
      printf 'formula|jq 1.1\n'
    fi
  }
  RESULTS=()

  do_brew_upgrade >/dev/null

  [[ "${RESULTS[*]}" == *"brew upgraded: jq"* ]]
}

# ---------- brew config editing / subcommands ----------

@test "save_brew_packages appends a brew section without changing other config" {
  cat > "$USER_CONFIG" <<'EOF'
source_repo = "me/tools"

[skill_groups]
web = ["gh:owner/repo|skills/web"]
EOF
  BREW_TAPS=(homebrew/cask)
  BREW_BREWS=(jq)
  BREW_CASKS=(docker)

  save_brew_packages

  grep -Fxq 'source_repo = "me/tools"' "$USER_CONFIG"
  grep -Fxq '[skill_groups]' "$USER_CONFIG"
  grep -Fxq '[brew]' "$USER_CONFIG"
  grep -Fxq 'taps = [' "$USER_CONFIG"
  grep -Fxq 'brews = [' "$USER_CONFIG"
  grep -Fxq 'casks = [' "$USER_CONFIG"
  grep -Fxq '  "jq",' "$USER_CONFIG"
  grep -Fxq '  "docker",' "$USER_CONFIG"
}

@test "save_brew_packages migrates the unified package key and preserves following sections" {
  cat > "$USER_CONFIG" <<'EOF'
[brew]
packages = [
  "jq",
  "docker",
]

[skill_groups]
web = ["gh:owner/repo|skills/web"]
EOF
  BREW_PACKAGES=(jq docker)
  brew() {
    [[ "$*" == "list --cask docker" ]]
  }

  save_brew_packages

  ! grep -Eq '^[[:space:]]*(packages|formulas)[[:space:]]*=' "$USER_CONFIG"
  grep -Fxq 'brews = [' "$USER_CONFIG"
  grep -Fxq 'casks = [' "$USER_CONFIG"
  grep -Fxq '  "jq",' "$USER_CONFIG"
  grep -Fxq '  "docker",' "$USER_CONFIG"
  grep -Fxq '[skill_groups]' "$USER_CONFIG"
  capture load_user_config_toml "$USER_CONFIG"
  [ "$status" -eq 0 ]
  [ "${BREW_BREWS[*]}" = "jq" ]
  [ "${BREW_CASKS[*]}" = "docker" ]
}

@test "save_brew_packages relocates an early brew table after root keys" {
  cat > "$USER_CONFIG" <<'EOF'
[brew]
brews = ["jq"]

skill_targets = ["common"]
enabled_groups = ["base"]

[skill_groups]
web = ["gh:owner/repo|skills/web"]
EOF
  BREW_BREWS=(jq docker)

  save_brew_packages

  [ "$(grep -n '^\[brew\]$' "$USER_CONFIG" | cut -d: -f1)" -gt \
    "$(grep -n '^\[skill_groups\]$' "$USER_CONFIG" | cut -d: -f1)" ]
  load_user_config_toml "$USER_CONFIG"
  [ "${SKILL_TARGETS[*]}" = "common" ]
}

@test "cmd_brew install installs a missing package and adds it to config" {
  local log="$BATS_TEST_TMPDIR/brew-cmd-install.log"
  brew() {
    printf '%s\n' "$*" >> "$log"
    case "$*" in
      "install visual-studio-code") return 0 ;;
      *) return 1 ;;
    esac
  }

  capture cmd_brew install visual-studio-code

  [ "$status" -eq 0 ]
  grep -Fxq "install visual-studio-code" "$log"
  grep -Fxq 'brews = [' "$USER_CONFIG"
  grep -Fxq '  "visual-studio-code",' "$USER_CONFIG"
}

@test "cmd_brew install does not change config when Homebrew fails" {
  brew() { return 1; }

  capture cmd_brew install broken

  [ "$status" -eq 1 ]
  [ ! -f "$USER_CONFIG" ]
}

@test "cmd_brew uninstall removes an installed package and updates config" {
  cat > "$USER_CONFIG" <<'EOF'
[brew]
brews = ["jq"]
casks = ["docker"]
EOF
  local log="$BATS_TEST_TMPDIR/brew-cmd-uninstall.log"
  BREW_BREWS=(jq)
  BREW_CASKS=(docker)
  brew() {
    printf '%s\n' "$*" >> "$log"
    case "$*" in
      "list --formula jq"|"uninstall jq") return 0 ;;
      *) return 1 ;;
    esac
  }

  capture cmd_brew uninstall jq

  [ "$status" -eq 0 ]
  grep -Fxq "uninstall jq" "$log"
  ! grep -Eq '^[[:space:]]*"jq",' "$USER_CONFIG"
  grep -Fxq 'casks = [' "$USER_CONFIG"
  grep -Fxq '  "docker",' "$USER_CONFIG"
}

@test "cmd_brew rejects option-shaped package names" {
  capture cmd_brew install --formula
  [ "$status" -eq 2 ]
  [[ "$output" == *"invalid Homebrew package name"* ]]
}

@test "manul brew install dispatches the standalone command and updates config" {
  local fake_bin="$BATS_TEST_TMPDIR/fake-bin"
  local log="$BATS_TEST_TMPDIR/brew-cli.log"
  mkdir -p "$fake_bin"
  cat > "$fake_bin/brew" <<'EOF'
#!/usr/bin/env bash
printf '%s\n' "$*" >> "$BREW_FAKE_LOG"
case "$1" in
  list) exit 1 ;;
  install) exit 0 ;;
  *) exit 1 ;;
esac
EOF
  chmod +x "$fake_bin/brew"

  capture env MANUL_LIB_ONLY=0 MANUL_CONFIG_DIR="$MANUL_CONFIG_DIR" \
    BREW_FAKE_LOG="$log" PATH="$fake_bin:$PATH" \
    bash "$MANUL_ROOT/manul.sh" brew install jq

  [ "$status" -eq 0 ]
  grep -Fxq "install jq" "$log"
  grep -Fxq 'brews = [' "$USER_CONFIG"
  grep -Fxq '  "jq",' "$USER_CONFIG"
}
