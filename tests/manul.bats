#!/usr/bin/env bats
# Tests for manul.sh's pure resolution/registry logic. The script is sourced
# with MANUL_LIB_ONLY=1 so only function definitions load (no steps run), and
# MANUL_CONFIG_DIR points at an isolated temp dir so no user state is touched.
#
# Note: manul.sh defines its own run() (the step runner), which shadows bats'
# `run`, and it sets `set -u`. Tests therefore use the capture() helper below
# instead of bats' `run`, and setup() restores `set +u` after sourcing.

setup() {
  MANUL_ROOT="$(cd "$BATS_TEST_DIRNAME/.." && pwd)"
  export MANUL_CONFIG_DIR="$BATS_TEST_TMPDIR/manul-config"
  mkdir -p "$MANUL_CONFIG_DIR"
  export MANUL_LIB_ONLY=1
  # shellcheck disable=SC1091
  source "$MANUL_ROOT/manul.sh"
  set +u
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
