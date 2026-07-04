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
  # manul.sh enables `set -u`; keep it active so tests run under the same
  # nounset discipline as production (issue #42). Re-assert it explicitly in
  # case sourcing details change.
  set -u
  # add_csv and should_run are defined after the MANUL_LIB_ONLY guard (they
  # belong to arg parsing / the run phase), so sourcing doesn't load them.
  # Extract just those top-level definitions and eval them here.
  eval "$(sed -n '/^add_csv() {/,/^}/p' "$MANUL_ROOT/manul.sh")"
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
