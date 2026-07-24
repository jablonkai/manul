#!/usr/bin/env bash
# ---------- init / bootstrap ----------
# `manul init` installs the full toolchain from scratch, then falls
# through to a normal update run (see RUN_INIT handling below). Every
# installer is idempotent: tools already present are skipped, so re-running
# `init` on a provisioned machine is safe.

# Optional checksum pinning for the staged remote installers (issue #45).
# Users can pin an installer to an expected SHA-256 via pin_sha256 in
# ~/.config/manul/config.toml — entries are "label|sha256", e.g.:
#   pin_sha256 = ["android|<sha>", "gen-ai|<sha>", "sdkman|<sha>", "flutter|<sha>"]
# Empty/unset by default: no pin configured means no behavior change.
# Homebrew's upstream curl|bash one-liner is deliberately left out (it is not
# staged via a temp file, so there is nothing to hash without restructuring).
_verify_sha() {  # label tmp — 0 if unpinned or matching, 1 on mismatch
  local label="$1" tmp="$2" entry expected actual
  for entry in ${MANUL_PIN_SHA256[@]+"${MANUL_PIN_SHA256[@]}"}; do
    [[ "${entry%%|*}" == "$label" ]] || continue
    expected="${entry#*|}"
    actual=$(shasum -a 256 "$tmp" | cut -d' ' -f1)
    [[ "$actual" == "$expected" ]] && return 0
    echo "error: $label installer checksum mismatch (expected $expected, got $actual)" >&2
    return 1
  done
  return 0  # no pin configured for this label — allow
}

# Raw installer commands. Each is wrapped in a function because run() executes
# a command via "$@" (not a shell pipeline), so the curl|bash one-liners and
# env-prefixed invocations need to live inside a function body.
install_homebrew()    { NONINTERACTIVE=1 /bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)"; }
install_android_cli() {
  # Google publishes a per-platform install.sh; it moves the binary into
  # /usr/local/bin (may prompt for sudo on macOS).
  local os arch _tmp
  os=$(uname -s | tr '[:upper:]' '[:lower:]')
  case "$(uname -m)" in
    arm64|aarch64) arch=arm64 ;;
    x86_64|amd64)  arch=x86_64 ;;
    *)             arch=$(uname -m) ;;
  esac
  _tmp=$(mktemp)
  local rc=0
  curl -fsSL "https://dl.google.com/android/cli/latest/${os}_${arch}/install.sh" -o "$_tmp" \
    && _verify_sha android "$_tmp" && bash -n "$_tmp" && bash "$_tmp" || rc=$?
  rm -f "$_tmp"
  return $rc
}
install_gen_ai() {
  local _tmp rc=0
  _tmp=$(mktemp)
  curl -fsSL https://picsart.com/gen-ai-cli/install.sh -o "$_tmp" \
    && _verify_sha gen-ai "$_tmp" && bash -n "$_tmp" && bash "$_tmp" || rc=$?
  rm -f "$_tmp"
  return $rc
}
install_sdkman() {
  local _tmp rc=0
  _tmp=$(mktemp)
  curl -fsSL https://get.sdkman.io -o "$_tmp" \
    && _verify_sha sdkman "$_tmp" && bash -n "$_tmp" && bash "$_tmp" || rc=$?
  rm -f "$_tmp"
  return $rc
}

# Manual Flutter install per https://docs.flutter.dev/install/manual — download
# the official stable zip and extract it (no Homebrew). Picks the right archive
# for the host arch from Flutter's release manifest, and verifies the zip
# against the manifest's sha256 before extracting (the manifest is
# authoritative, so this check is unconditional — issue #62). jq is pulled via
# brew if missing; brew is already present by the time this runs.
install_flutter() {
  local arch json base archive expected actual url tmp
  case "$(uname -m)" in
    arm64|aarch64) arch=arm64 ;;
    *)             arch=x64 ;;
  esac
  have jq || brew install jq >/dev/null 2>&1 || true
  json=$(curl -fsSL https://storage.googleapis.com/flutter_infra_release/releases/releases_macos.json) || return 1
  base=$(printf '%s' "$json" | jq -r '.base_url')
  archive=$(printf '%s' "$json" | jq -r --arg a "$arch" \
    '.current_release.stable as $h | .releases[] | select(.hash==$h and .dart_sdk_arch==$a) | .archive' | head -1)
  expected=$(printf '%s' "$json" | jq -r --arg a "$arch" \
    '.current_release.stable as $h | .releases[] | select(.hash==$h and .dart_sdk_arch==$a) | .sha256' | head -1)
  [[ -n "$base" && -n "$archive" && "$archive" != "null" ]] || return 1
  # Fail closed: a manifest entry without a sha256 means we can't verify.
  if [[ -z "$expected" || "$expected" == "null" ]]; then
    echo "error: Flutter release manifest has no sha256 for $archive" >&2
    return 1
  fi
  url="$base/$archive"
  tmp=$(mktemp -d) || return 1
  if ! curl -fsSL "$url" -o "$tmp/flutter.zip"; then rm -rf "$tmp"; return 1; fi
  actual=$(shasum -a 256 "$tmp/flutter.zip" | cut -d' ' -f1)
  if [[ "$actual" != "$expected" ]]; then
    echo "error: Flutter SDK checksum mismatch (expected $expected, got $actual)" >&2
    rm -rf "$tmp"
    return 1
  fi
  # Honor an optional user pin ("flutter|<sha256>" in pin_sha256) on top of the
  # unconditional manifest check above (issue #63).
  if ! _verify_sha flutter "$tmp/flutter.zip"; then rm -rf "$tmp"; return 1; fi
  mkdir -p "$(dirname "$FLUTTER_DIR")"
  # The zip already contains a top-level flutter/ dir.
  if ! unzip -q "$tmp/flutter.zip" -d "$(dirname "$FLUTTER_DIR")"; then rm -rf "$tmp"; return 1; fi
  rm -rf "$tmp"
}

# Append a line to ~/.zprofile once (idempotent), so a new shell keeps the PATH.
add_to_zprofile() {  # line
  local line="$1" prof="$HOME/.zprofile"
  grep -qsF -- "$line" "$prof" 2>/dev/null && return 0
  printf '%s\n' "$line" >> "$prof"
}

# Printed at the very end of an `init` run: the installers above don't log you
# in, so list the tools that still need interactive authentication.
print_auth_reminder() {
  echo
  hr "$C_INIT"
  printf '%s%s⚠ Manual authentication still required%s\n' "${BOLD}" "$C_INIT" "${RESET}"
  hr "$C_INIT"
  printf '%sThe installers do not sign you in. Authenticate these before first use:%s\n' "${DIM}" "${RESET}"
  printf '  %-14s %s\n' "gh"            "gh auth login"
  printf '  %-14s %s\n' "Claude Code"   "claude  → then /login"
  printf '  %-14s %s\n' "Codex"         "codex  → sign in on first run"
  printf '  %-14s %s\n' "Antigravity"   "agy  → sign in on first run"
  printf '  %-14s %s\n' "Cursor"        "cursor-agent login"
  printf '  %-14s %s\n' "Kiro"          "kiro-cli  → sign in on first run"
  printf '  %-14s %s\n' "Copilot"       "copilot  → GitHub sign-in on first run"
  printf '  %-14s %s\n' "OpenCode"      "opencode auth login"
  printf '  %-14s %s\n' "Kilo"          "kilo  → sign in on first run"
  printf '  %-14s %s\n' "Picsart gen-ai" "gen-ai login"
  printf '  %-14s %s\n' "context7"      "ctx7  → set your Context7 API key if prompted"
}

# Install $cmd via $installer only if missing; record via run()/skip().
ensure_cmd() {  # cmd label installer-cmd [args...]
  local cmd="$1" label="$2"; shift 2
  if have "$cmd"; then
    skip "install $label" "already installed"
  else
    run "install $label" "$@"
    hash -r 2>/dev/null
  fi
}

ensure_brew_formula() {  # cmd formula
  local cmd="$1" formula="$2"
  if ! have brew; then skip "install $formula" "brew not available"; return; fi
  if have "$cmd"; then skip "install $formula" "already installed"; return; fi
  run "brew install $formula" brew install "$formula"
  hash -r 2>/dev/null
}

ensure_brew_cask() {  # cmd cask
  local cmd="$1" cask="$2"
  if ! have brew; then skip "install $cask" "brew not available"; return; fi
  if have "$cmd"; then skip "install $cask" "already installed"; return; fi
  run "brew install --cask $cask" brew install --cask "$cask"
  hash -r 2>/dev/null
}

do_init() {
  # Prepend the dirs installers drop binaries into so the `have` checks below
  # (and the trailing manul run) can see them this session.
  export PATH="$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:$FLUTTER_DIR/bin:$PATH"

  # 0. Xcode Command Line Tools — provides git + compilers and is a hard
  #    prerequisite for Homebrew, so install it first. `xcode-select --install`
  #    opens a GUI dialog and returns immediately; the rest proceeds once done.
  if xcode-select -p >/dev/null 2>&1; then
    skip "install Xcode Command Line Tools" "already installed"
  else
    run "install Xcode Command Line Tools" xcode-select --install
  fi

  # 1. Homebrew — base package manager for most tools below.
  ensure_cmd brew "Homebrew" install_homebrew
  # Load brew into this shell so the formula/cask installs can run.
  if have brew; then
    eval "$(brew shellenv)"
  elif [[ -x /opt/homebrew/bin/brew ]]; then
    eval "$(/opt/homebrew/bin/brew shellenv)"
  elif [[ -x /usr/local/bin/brew ]]; then
    eval "$(/usr/local/bin/brew shellenv)"
  fi
  hash -r 2>/dev/null

  # 2. Android CLI, then initialize its environment (skills etc).
  ensure_cmd android "Android CLI" install_android_cli
  if have android; then
    run "android init" android init
  else
    skip "android init" "android not installed"
  fi

  # 2b. Android SDK — use the android CLI's own package manager to pull the core
  #     SDK components: platform-tools (adb/fastboot), the emulator, a recent
  #     platform, and matching build-tools. `android sdk install` defaults each
  #     package to its latest version and is idempotent (already-installed
  #     packages are no-ops), so re-running is safe. Bump the API level here when
  #     a newer stable platform is needed.
  if have android; then
    run "android sdk install (${ANDROID_SDK_PACKAGES[*]})" \
      android sdk install "${ANDROID_SDK_PACKAGES[@]}"
  else
    skip "android sdk install" "android not installed"
  fi

  # 3. Tooling via Homebrew, driven by the INIT_BREW_FORMULAS / INIT_BREW_CASKS
  #    config lists ("CMD|PACKAGE" — install PACKAGE when CMD is missing).
  local entry cmd pkg
  for entry in ${INIT_BREW_FORMULAS[@]+"${INIT_BREW_FORMULAS[@]}"}; do
    IFS='|' read -r cmd pkg <<< "$entry"
    ensure_brew_formula "$cmd" "$pkg"
  done

  # git — always install Homebrew's git, even though the Command Line Tools
  # already provide one. Keyed on brew's own install state (not `have git`,
  # which the CLT git satisfies); brew is earlier in PATH via `brew shellenv`,
  # so its git takes precedence over /usr/bin/git once installed.
  if ! have brew; then
    skip "install git" "brew not available"
  elif brew list --formula git >/dev/null 2>&1; then
    skip "brew install git" "already installed"
  else
    run "brew install git" brew install git
    hash -r 2>/dev/null
  fi

  # 4. Agent CLI casks (delegation fleet from CLAUDE.md), same config-driven
  #    "CMD|PACKAGE" scheme as the formulas above.
  for entry in ${INIT_BREW_CASKS[@]+"${INIT_BREW_CASKS[@]}"}; do
    IFS='|' read -r cmd pkg <<< "$entry"
    ensure_brew_cask "$cmd" "$pkg"
  done

  # 4a. User-managed Homebrew packages. Unlike the init-specific lists above,
  # these use Homebrew package names directly and may contain formulae, casks,
  # or fully-qualified tap names in one list.
  if ((${#BREW_PACKAGES[@]})); then
    install_configured_brew_packages
  fi

  # 4b. Wire rtk into each installed agent, driven by RTK_AGENTS
  #     ("LABEL|CMD|RTK_INIT_ARGS"). `rtk init` writes the agent's
  #     RTK.md/instructions and patches its hook config; it's idempotent
  #     (re-runs report "already up to date").
  local label args
  if have rtk; then
    for entry in ${RTK_AGENTS[@]+"${RTK_AGENTS[@]}"}; do
      IFS='|' read -r label cmd args <<< "$entry"
      if have "$cmd"; then
        # $args is a space-separated flag list; word-splitting is intended.
        # shellcheck disable=SC2086
        run "rtk init → $label" rtk init $args
      else
        skip "rtk init → $label" "$cmd not installed"
      fi
    done
  else
    skip "rtk init (agent hooks)" "rtk not installed"
  fi

  # 5. Extra CLIs.
  ensure_cmd gen-ai "Picsart gen-ai CLI" install_gen_ai
  # skills.sh — backs the `skills`/`android-skills` steps (agent skill sync).
  if have npm; then
    ensure_cmd skills "skills.sh CLI" npm install -g skills@latest
  else
    skip "install skills.sh CLI" "npm not installed"
  fi
  if have npm; then
    ensure_cmd ctx7 "context7 CLI (ctx7)" npm install -g ctx7@latest
  else
    skip "install context7 CLI (ctx7)" "npm not installed"
  fi
  # playwright-cli — backs the repo's playwright-cli skill (browser automation).
  # Browsers download lazily on first use; note that the trailing cleanup step
  # wipes ~/Library/Caches/ms-playwright via the blanket ~/Library/Caches/* rm,
  # so don't warm them up here (they'd be deleted immediately).
  if have npm; then
    ensure_cmd playwright-cli "Playwright CLI" npm install -g @playwright/cli@latest
  else
    skip "install Playwright CLI" "npm not installed"
  fi
  # markitdown — required by the repo's own markitdown skill (a pipx package).
  if have pipx; then
    ensure_cmd markitdown "markitdown[all]" pipx install 'markitdown[all]'
  else
    skip "install markitdown[all]" "pipx not installed"
  fi

  # 6. Flutter SDK — manual install (downloaded zip, not Homebrew). Add its bin
  #    to PATH for this session and persist it in ~/.zprofile.
  ensure_cmd flutter "Flutter SDK (manual)" install_flutter
  if [[ -x "$FLUTTER_DIR/bin/flutter" ]]; then
    export PATH="$FLUTTER_DIR/bin:$PATH"
    add_to_zprofile "export PATH=\"$FLUTTER_DIR/bin:\$PATH\""
    hash -r 2>/dev/null
  fi

  # 7. SDKMAN provides `sdk`; the trailing manul `sdk` step then runs
  #    `sdk install kotlintoolchain`, so the Kotlin toolchain lands there.
  if [[ -s "$HOME/.sdkman/bin/sdkman-init.sh" ]]; then
    skip "install SDKMAN" "already installed"
  else
    run "install SDKMAN" install_sdkman
  fi
}
