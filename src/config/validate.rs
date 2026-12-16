/// Validates a `flutter_channel` value. Empty means "leave the channel
/// unchanged". Otherwise the value is passed to `flutter channel` as a single
/// argument, so it must not look like an option and must only contain
/// `[A-Za-z0-9._-]`.
pub fn validate_flutter_channel(value: &str) -> Result<(), String> {
    if value.is_empty() {
        return Ok(());
    }
    if value.starts_with('-') {
        return Err(format!(
            "invalid flutter_channel '{value}' (must not start with '-')"
        ));
    }
    if !value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err(format!(
            "invalid flutter_channel '{value}' (allowed characters: A-Z a-z 0-9 . _ -)"
        ));
    }
    Ok(())
}

/// Validates a `flutter_version` value. Empty means "latest stable".
/// Otherwise it is matched literally against the release manifest's
/// `version` field, so it must not look like an option and must only contain
/// `[A-Za-z0-9._+-]` (e.g. `3.24.3`, `3.27.0-0.1.pre`, `v1.12.13+hotfix.9`).
pub fn validate_flutter_version(value: &str) -> Result<(), String> {
    if value.is_empty() {
        return Ok(());
    }
    if value.starts_with('-') {
        return Err(format!(
            "invalid flutter_version '{value}' (must not start with '-')"
        ));
    }
    if value.len() > 64
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
    {
        return Err(format!(
            "invalid flutter_version '{value}' (allowed characters: A-Z a-z 0-9 . _ + -, max 64)"
        ));
    }
    Ok(())
}

/// Validates a `flutter_dir` value after `~` expansion. The SDK is renamed
/// into exactly this path, so it must be absolute with a parent directory.
/// It is also written into a double-quoted `export PATH=...` line in
/// `~/.zprofile`, so it must not contain `"`, `\`, `$`, a backtick or a
/// newline, which the shell would interpret there.
pub fn validate_flutter_dir(value: &std::path::Path) -> Result<(), String> {
    let text = value.to_string_lossy();
    if !value.is_absolute() || value.parent().is_none() {
        return Err(format!(
            "invalid flutter_dir '{text}' (must be an absolute path below /, or start with ~/)"
        ));
    }
    if text
        .chars()
        .any(|c| matches!(c, '"' | '\\' | '$' | '`' | '\n' | '\r'))
    {
        return Err(format!(
            "invalid flutter_dir {text:?} (must not contain \", \\, $, ` or newlines)"
        ));
    }
    Ok(())
}

/// Validates a `manul_install_path` value after `~` expansion. Self-update
/// installs the binary at exactly this path, so it must be absolute and name
/// a file below `/`; a relative value would resolve against the current
/// directory and install somewhere different on every run.
pub fn validate_manul_install_path(value: &std::path::Path) -> Result<(), String> {
    if !value.is_absolute() || value.parent().is_none() || value.file_name().is_none() {
        return Err(format!(
            "invalid manul_install_path '{}' (must be an absolute path below /, or start with ~/)",
            value.display()
        ));
    }
    Ok(())
}

/// Parses an exact stable Xcode version (`MAJOR.MINOR` or
/// `MAJOR.MINOR.PATCH`, ASCII digits only, at most 4 digits per component)
/// into a comparable `[major, minor, patch]` key; `26.0` and `26.0.0` are
/// equal. Beta/RC/prerelease strings, whitespace, and anything that could be
/// read as an option are rejected by construction.
pub fn xcode_version_key(value: &str) -> Option<[u32; 3]> {
    let parts: Vec<&str> = value.split('.').collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let mut key = [0; 3];
    for (slot, part) in key.iter_mut().zip(&parts) {
        if part.is_empty() || part.len() > 4 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    Some(key)
}

/// Validates an Xcode version from `[xcode].version` or a project
/// `.xcode-version` file (see [`xcode_version_key`]). The error escapes the
/// value, which may come from an untrusted repository.
pub fn validate_xcode_version(value: &str) -> Result<(), String> {
    xcode_version_key(value).map(|_| ()).ok_or_else(|| {
        format!(
            "invalid Xcode version '{}' (expected an exact stable version such as \"26.0\" or \"16.4.1\"; beta, RC and prerelease versions are not allowed)",
            crate::skills::escape_control(value)
        )
    })
}

/// Simulator platforms accepted in `[xcode].runtimes`.
pub const XCODE_RUNTIME_PLATFORMS: &[&str] = &["iOS", "watchOS", "tvOS", "visionOS"];

/// Validates an `[xcode].runtimes` entry: exactly `<Platform> <version>`
/// separated by a single space, where the platform is one of
/// [`XCODE_RUNTIME_PLATFORMS`] (case-sensitive) and the version is an exact
/// stable version (e.g. `iOS 26.0`). Returns the platform and version key
/// for duplicate detection.
pub fn xcode_runtime_key(value: &str) -> Option<(&str, [u32; 3])> {
    let (platform, version) = value.split_once(' ')?;
    if !XCODE_RUNTIME_PLATFORMS.contains(&platform) {
        return None;
    }
    Some((platform, xcode_version_key(version)?))
}

/// Reads the contents of a project `.xcode-version` file as untrusted data:
/// exactly one non-empty line (surrounding whitespace and a trailing newline
/// are ignored) holding an exact stable Xcode version.
pub fn parse_xcode_version_file(text: &str) -> Result<String, String> {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let version = lines
        .next()
        .ok_or_else(|| "empty file (expected one Xcode version)".to_string())?;
    if lines.next().is_some() {
        return Err("expected exactly one line with an Xcode version".into());
    }
    validate_xcode_version(version)?;
    Ok(version.to_owned())
}

/// Validates a chezmoi dotfiles repository from `[chezmoi].repo` or
/// `manul init --chezmoi-repo`, which is passed to `chezmoi init` as a single
/// argument. Accepted forms:
///
/// - `https://host[:port]/path` and `ssh://[user@]host[:port]/path`
/// - scp-like `user@host:path` (e.g. `git@github.com:owner/dotfiles.git`)
/// - chezmoi's GitHub shorthand `owner` or `owner/repo`
///
/// Leading `-`, whitespace, control and non-ASCII characters, other URL
/// schemes (`file://`, `http://`, ...) and git `<transport>::<address>`
/// forms are rejected, so the value can never be read as an option or select
/// a command-executing transport.
pub fn validate_chezmoi_repo(repo: &str) -> Result<(), String> {
    if valid_chezmoi_repo(repo) {
        Ok(())
    } else {
        Err(format!(
            "invalid chezmoi repository '{repo}' (expected https://host/path, ssh://[user@]host/path, user@host:path, or GitHub shorthand owner or owner/repo; no leading '-', whitespace or control characters)"
        ))
    }
}

fn valid_chezmoi_repo(repo: &str) -> bool {
    fn name(s: &str) -> bool {
        !s.is_empty()
            && s.len() <= 100
            && s.starts_with(|c: char| c.is_ascii_alphanumeric())
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    }
    fn host(s: &str) -> bool {
        !s.is_empty()
            && s.len() <= 253
            && s.starts_with(|c: char| c.is_ascii_alphanumeric())
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || ".-".contains(c))
    }
    fn host_port(s: &str) -> bool {
        match s.split_once(':') {
            Some((h, port)) => {
                host(h)
                    && !port.is_empty()
                    && port.len() <= 5
                    && port.bytes().all(|b| b.is_ascii_digit())
            }
            None => host(s),
        }
    }
    fn path(s: &str) -> bool {
        !s.is_empty() && !s.starts_with('-') && !s.contains(':') && !s.contains('@')
    }
    if repo.is_empty()
        || repo.len() > 512
        || repo.starts_with('-')
        || repo.contains("::")
        || !repo
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._~:/@%+-".contains(c))
    {
        return false;
    }
    if let Some(rest) = repo.strip_prefix("https://") {
        return rest
            .split_once('/')
            .is_some_and(|(authority, p)| host_port(authority) && path(p));
    }
    if let Some(rest) = repo.strip_prefix("ssh://") {
        return rest.split_once('/').is_some_and(|(authority, p)| {
            let hp = match authority.split_once('@') {
                Some((user, hp)) => {
                    if !name(user) {
                        return false;
                    }
                    hp
                }
                None => authority,
            };
            host_port(hp) && path(p)
        });
    }
    if repo.contains("://") {
        return false;
    }
    if let Some((user, rest)) = repo.split_once('@') {
        return rest
            .split_once(':')
            .is_some_and(|(h, p)| name(user) && host(h) && path(p));
    }
    let segments: Vec<&str> = repo.split('/').collect();
    segments.len() <= 2 && segments.iter().all(|s| name(s))
}

/// Validates a crates.io package name passed to `cargo install` /
/// `cargo install-update` as a single argument: it must start with an ASCII
/// alphanumeric (so it can never be read as an option) and contain only
/// `[A-Za-z0-9_-]`, at most 64 characters (the crates.io limit).
pub fn valid_cargo_crate(s: &str) -> bool {
    s.len() <= 64
        && s.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Normalizes a Cargo crate name for comparison: crates.io treats names that
/// differ only in case or in `-` versus `_` as the same crate.
pub fn normalize_cargo_name(name: &str) -> String {
    name.to_ascii_lowercase().replace('_', "-")
}

/// Splits a `[cargo].tools` entry into its crate name and optional exact
/// version pin: `name` or `name@MAJOR.MINOR.PATCH[-pre]`. The name must pass
/// [`valid_cargo_crate`] and the pin must be an exact semver version (digits,
/// optional dot-separated `[A-Za-z0-9-]` pre-release), so neither part can be
/// read as an option. Returns `None` for anything else (ranges, build
/// metadata, empty parts).
pub fn cargo_tool_spec(spec: &str) -> Option<(&str, Option<&str>)> {
    let (name, version) = match spec.split_once('@') {
        Some((name, version)) => (name, Some(version)),
        None => (spec, None),
    };
    if !valid_cargo_crate(name) {
        return None;
    }
    let Some(version) = version else {
        return Some((name, None));
    };
    let (release, pre) = match version.split_once('-') {
        Some((release, pre)) => (release, Some(pre)),
        None => (version, None),
    };
    let release_ok = version.len() <= 64
        && release.split('.').count() == 3
        && release
            .split('.')
            .all(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    let pre_ok = pre.is_none_or(|pre| {
        pre.split('.')
            .all(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
    });
    (release_ok && pre_ok).then_some((name, Some(version)))
}

/// Validates an SDKMAN candidate name (e.g. `java`, `kotlin`,
/// `kotlintoolchain`) passed to `sdk install`/`sdk upgrade` as a single
/// argument: it must start with an ASCII lowercase letter or digit (so it can
/// never be read as an option) and contain only `[a-z0-9_-]`, at most 64
/// characters.
pub fn valid_sdkman_candidate(s: &str) -> bool {
    s.len() <= 64
        && s.chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// Returns the package name of a registry spec passed to `npm install -g` as
/// a single argument (`name`, `@scope/name`, each optionally followed by
/// `@<version, range or dist-tag>`), or `None` when the spec is invalid.
///
/// Name segments must start with an ASCII alphanumeric (so the spec can never
/// be read as an option, a path, a URL or a git/file specifier) and contain
/// only `[A-Za-z0-9._~-]`. Version specs are limited to
/// `[A-Za-z0-9.+_~^<>=*-]`, which excludes whitespace, control characters and
/// `||` ranges.
pub fn npm_package_name(spec: &str) -> Option<&str> {
    fn segment(s: &str) -> bool {
        s.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "._~-".contains(c))
    }
    if spec.len() > 256 {
        return None;
    }
    let (name, version) = match spec.strip_prefix('@') {
        Some(rest) => {
            let (scope, tail) = rest.split_once('/')?;
            let pkg_len = tail.find('@').unwrap_or(tail.len());
            if !segment(scope) || !segment(&tail[..pkg_len]) {
                return None;
            }
            let name_len = 1 + scope.len() + 1 + pkg_len;
            (&spec[..name_len], &spec[name_len..])
        }
        None => {
            let name_len = spec.find('@').unwrap_or(spec.len());
            if !segment(&spec[..name_len]) {
                return None;
            }
            (&spec[..name_len], &spec[name_len..])
        }
    };
    if name.len() > 214 {
        return None;
    }
    if let Some(version) = version.strip_prefix('@')
        && (version.is_empty()
            || !version
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ".+_~^<>=*-".contains(c)))
    {
        return None;
    }
    Some(name)
}

/// Returns the package name of a requirement passed to `uv tool install` as
/// a single argument, or `None` when the spec is invalid.
///
/// Accepted form (a whitespace-free PEP 508 subset):
/// `name[extra,...]<op><version>,<op><version>...` where `name` and extras
/// start and end with an ASCII alphanumeric and contain only
/// `[A-Za-z0-9._-]`, operators are `==`, `!=`, `<=`, `>=`, `<`, `>`, `~=` or
/// `===`, and versions use `[A-Za-z0-9.*+!_-]`. Because the name must start
/// with an alphanumeric and `@`, `/`, `:`, `;`, quotes and whitespace are
/// never accepted, a spec can never be read as an option, a URL, a path or
/// an environment marker.
pub fn uv_tool_name(spec: &str) -> Option<&str> {
    fn identifier(s: &str) -> bool {
        s.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
            && s.chars().last().is_some_and(|c| c.is_ascii_alphanumeric())
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    }
    fn clause(s: &str) -> bool {
        let Some(version) = ["===", "==", "!=", "<=", ">=", "~=", "<", ">"]
            .iter()
            .find_map(|op| s.strip_prefix(op))
        else {
            return false;
        };
        !version.is_empty()
            && version
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '*')
            && version
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ".*+!_-".contains(c))
    }
    if spec.len() > 256 {
        return None;
    }
    let name_len = spec
        .find(|c: char| !(c.is_ascii_alphanumeric() || "._-".contains(c)))
        .unwrap_or(spec.len());
    let (name, mut rest) = spec.split_at(name_len);
    if name.len() > 128 || !identifier(name) {
        return None;
    }
    if let Some(extras) = rest.strip_prefix('[') {
        let (extras, tail) = extras.split_once(']')?;
        if !extras.split(',').all(identifier) {
            return None;
        }
        rest = tail;
    }
    if !rest.is_empty() && !rest.split(',').all(clause) {
        return None;
    }
    Some(name)
}

/// Normalizes a Python package name as in PEP 503 (lowercase, runs of
/// `-`, `_` and `.` collapsed to `-`), matching how uv records tool names.
pub fn normalize_python_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut separator = false;
    for c in name.chars() {
        if "-_.".contains(c) {
            separator = true;
            continue;
        }
        if separator && !out.is_empty() {
            out.push('-');
        }
        separator = false;
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// Characters and shape shared by every `[brew]` entry: option-safe, no
/// `..`, and no empty or `.` path segment (so no URL or absolute path).
pub(crate) fn valid_brew_entry(s: &str) -> bool {
    !s.starts_with('-')
        && !s.contains("..")
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "@+._/:-".contains(c))
        && s.split('/')
            .all(|segment| !segment.is_empty() && segment != ".")
}

/// A formula or cask name, optionally tap-qualified (`python@3.12`,
/// `user/tap/name`).
pub fn valid_brew_package(s: &str) -> bool {
    valid_brew_entry(s) && !s.contains(':')
}

/// A tap name: exactly `USER/REPO`.
pub fn valid_brew_tap(s: &str) -> bool {
    valid_brew_package(s) && s.matches('/').count() == 1
}

/// A VS Code extension id, optionally pinned: `publisher.name[@version]`. A
/// `.vsix` suffix is rejected because `code` would install a local file.
pub fn valid_vscode_extension(s: &str) -> bool {
    fn identifier(s: &str, extra: &str) -> bool {
        s.starts_with(|c: char| c.is_ascii_alphanumeric())
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
    }
    let (id, version) = s
        .split_once('@')
        .map_or((s, None), |(id, version)| (id, Some(version)));
    !s.contains("..")
        && !s.to_ascii_lowercase().ends_with(".vsix")
        && id
            .split_once('.')
            .is_some_and(|(publisher, name)| identifier(publisher, "_-") && identifier(name, "._-"))
        && version.is_none_or(|version| identifier(version, "+._-"))
}

/// A Whalebrew Docker image reference such as `whalebrew/wget:1.0` or
/// `localhost:5000/tools/wget@sha256:...`.
pub fn valid_whalebrew_image(s: &str) -> bool {
    valid_brew_entry(s)
}

/// A Mac App Store id as `mas` lists it: ASCII digits only. App names would
/// never match `mas list` and fail on every run.
pub fn valid_mas_id(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// An `agents` entry becomes the file name `~/.claude/agents/<name>.md`, so
/// it must be a single safe path segment: `[A-Za-z0-9._-]`, not starting with
/// `.` or `-`.
pub fn valid_agent_name(s: &str) -> bool {
    !s.starts_with(['.', '-'])
        && !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

/// A path inside the source repository (`agents_path`, `claude_md_path`)
/// that is interpolated into a `gh api repos/<repo>/contents/<path>` URL:
/// no `..` segment and no `?`/`#` that would change the request.
pub fn valid_repo_content_path(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && !s.contains(['?', '#'])
        && !s.chars().any(char::is_whitespace)
        && s.split('/').all(|segment| segment != "..")
}

/// An `init_brew_formulas`/`init_brew_casks` entry: `COMMAND|PACKAGE`, where
/// the command is a bare program name and the package a Homebrew name.
pub fn valid_init_brew_entry(s: &str) -> bool {
    s.split_once('|')
        .is_some_and(|(cmd, package)| valid_command_name(cmd) && valid_brew_package(package))
}

/// An `android_sdk_packages` entry passed to `android sdk install`, e.g.
/// `platforms/android-35` or `system-images;android-35;google_apis;arm64-v8a`.
pub fn valid_android_sdk_package(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-/;".contains(c))
}

/// An `rtk_agents` entry: `NAME|COMMAND|RTK INIT FLAGS`. The flags are passed
/// to `rtk init` by design; the command is looked up on `PATH`.
pub fn valid_rtk_agent(s: &str) -> bool {
    let parts: Vec<_> = s.split('|').collect();
    parts.len() == 3 && !parts[0].trim().is_empty() && valid_command_name(parts[1])
}

fn valid_command_name(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manul_install_path_must_be_absolute_file() {
        use std::path::Path;
        assert!(validate_manul_install_path(Path::new("/usr/local/bin/manul")).is_ok());
        for bad in ["manul", "bin/manul", "./manul", "~/bin/manul", "/", ""] {
            let err = validate_manul_install_path(Path::new(bad)).unwrap_err();
            assert!(err.contains("invalid manul_install_path"), "{bad}: {err}");
        }
    }

    #[test]
    fn validates_agent_names_and_repo_paths() {
        assert!(valid_agent_name("code-reviewer_2.v1"));
        for bad in ["", "../../.config/foo", "a/b", ".hidden", "-x", "a b"] {
            assert!(!valid_agent_name(bad), "{bad}");
        }
        assert!(valid_repo_content_path("instructions/CLAUDE.md"));
        for bad in ["", "../x", "a/../b", "a?ref=x", "a#b", "-x", "a b"] {
            assert!(!valid_repo_content_path(bad), "{bad}");
        }
    }

    #[test]
    fn validates_init_lists() {
        assert!(valid_init_brew_entry("mo|tw93/tap/mole"));
        for bad in ["gh", "-x|gh", "gh|-x", "|gh", "gh|"] {
            assert!(!valid_init_brew_entry(bad), "{bad}");
        }
        assert!(valid_android_sdk_package("build-tools/35.0.0"));
        assert!(valid_android_sdk_package(
            "system-images;android-35;google_apis;arm64-v8a"
        ));
        for bad in ["", "--licenses", "a b"] {
            assert!(!valid_android_sdk_package(bad), "{bad}");
        }
        assert!(valid_rtk_agent("Claude Code|claude|--global --auto-patch"));
        for bad in ["Claude|claude", "Claude|-x|--global", "|claude|--global"] {
            assert!(!valid_rtk_agent(bad), "{bad}");
        }
    }

    #[test]
    fn validates_sdkman_candidates() {
        for ok in [
            "java",
            "kotlin",
            "kotlintoolchain",
            "jbang",
            "spring-boot",
            "a_1",
            "0x",
        ] {
            assert!(valid_sdkman_candidate(ok), "{ok}");
        }
        let long = "a".repeat(65);
        for bad in [
            "", "-x", "--help", "_x", "Java", "a b", "a;rm", "a/b", "a.b", "a'b", "é", &long,
        ] {
            assert!(!valid_sdkman_candidate(bad), "{bad}");
        }
    }

    #[test]
    fn validates_cargo_crate_names() {
        for ok in ["cargo-edit", "cargo_nextest", "ripgrep", "0x", "A1"] {
            assert!(valid_cargo_crate(ok), "{ok}");
        }
        for bad in ["", "-x", "_x", "--locked", "a.b", "a+b", "a b"] {
            assert!(!valid_cargo_crate(bad), "{bad}");
        }
    }

    #[test]
    fn parses_cargo_tool_specs() {
        assert_eq!(cargo_tool_spec("ripgrep"), Some(("ripgrep", None)));
        assert_eq!(
            cargo_tool_spec("cargo-edit@0.13.0"),
            Some(("cargo-edit", Some("0.13.0")))
        );
        assert_eq!(
            cargo_tool_spec("x@1.0.0-rc.1"),
            Some(("x", Some("1.0.0-rc.1")))
        );
        for bad in [
            "",
            "@1.0.0",
            "-x@1.0.0",
            "x@",
            "x@1.0",
            "x@^1.0.0",
            "x@=1.0.0",
            "x@v1.0.0",
            "x@1.0.0+b",
            "x@1.0.0-",
            "x@1.0.0-a..b",
            "x@1.0.0@2",
            "x@--locked",
            "x@1.x.0",
        ] {
            assert_eq!(cargo_tool_spec(bad), None, "{bad}");
        }
    }

    #[test]
    fn validates_npm_package_specs() {
        for (spec, name) in [
            ("ctx7", "ctx7"),
            ("ctx7@latest", "ctx7"),
            ("@playwright/cli@latest", "@playwright/cli"),
            ("@scope/pkg", "@scope/pkg"),
            ("typescript@5.4.2", "typescript"),
            ("eslint@^9.0.0", "eslint"),
            ("pkg@>=1.2.0-beta.1", "pkg"),
            ("JSONStream@1.x", "JSONStream"),
        ] {
            assert_eq!(npm_package_name(spec), Some(name), "{spec}");
        }
        for bad in [
            "",
            "-g",
            "--prefix=/tmp",
            "@",
            "@scope",
            "@scope/",
            "@/pkg",
            "@-x/pkg",
            "pkg@",
            ".hidden",
            "_private",
            "../x",
            "a/b",
            "github:user/repo",
            "https://example.com/x.tgz",
            "file:../x",
            "a b",
            "a\tb",
            "a\nb",
            "pkg@1 || 2",
            "pkg@$(id)",
            "é",
        ] {
            assert_eq!(npm_package_name(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn validates_uv_tool_specs() {
        for (spec, name) in [
            ("ruff", "ruff"),
            ("pre-commit", "pre-commit"),
            ("black==24.8.0", "black"),
            ("mkdocs>=1,<2", "mkdocs"),
            ("httpie~=3.2", "httpie"),
            ("pkg!=1.0,>=0.9", "pkg"),
            ("pkg==1.2.*", "pkg"),
            ("pkg===1.0-local", "pkg"),
            ("mkdocs[i18n]", "mkdocs"),
            ("markitdown[all]>=0.1", "markitdown"),
            ("zope.interface", "zope.interface"),
            ("A", "A"),
        ] {
            assert_eq!(uv_tool_name(spec), Some(name), "{spec}");
        }
        for bad in [
            "",
            "-p",
            "--force",
            "--with=evil",
            "_x",
            "x_",
            ".hidden",
            "./tool",
            "../tool",
            "/abs/tool",
            "~/tool",
            "a/b",
            "https://example.com/x.whl",
            "git+https://github.com/a/b",
            "pkg @ https://example.com/x.whl",
            "pkg@https://example.com/x.whl",
            "pkg; python_version>'3'",
            "pkg>=1 ,<2",
            "a b",
            "a\tb",
            "a\nb",
            "a\u{7}",
            "pkg==",
            "pkg=1",
            "pkg>=1,",
            "pkg[",
            "pkg[]",
            "pkg[a b]",
            "pkg[-x]",
            "pkg>=$(id)",
            "é",
        ] {
            assert_eq!(uv_tool_name(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn normalizes_python_names() {
        assert_eq!(normalize_python_name("Pre_Commit"), "pre-commit");
        assert_eq!(normalize_python_name("zope.interface"), "zope-interface");
        assert_eq!(normalize_python_name("a--_b"), "a-b");
    }

    #[test]
    fn xcode_version_keys_normalize_patch() {
        assert_eq!(xcode_version_key("26.0"), Some([26, 0, 0]));
        assert_eq!(xcode_version_key("26.0.0"), xcode_version_key("26.0"));
        assert_eq!(xcode_version_key("16.4.1"), Some([16, 4, 1]));
        assert_eq!(xcode_version_key("+16.4"), None);
        assert_eq!(xcode_version_key("16.4 "), None);
    }

    #[test]
    fn parses_xcode_version_files_as_data() {
        assert_eq!(parse_xcode_version_file("16.4\n").unwrap(), "16.4");
        assert_eq!(
            parse_xcode_version_file("  26.0.1\r\n\n").unwrap(),
            "26.0.1"
        );
        for bad in ["", "\n", "16.4\n26.0\n", "16.0 Beta 3", "$(id)", "--latest"] {
            assert!(parse_xcode_version_file(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn validates_chezmoi_repositories() {
        for ok in [
            "user",
            "user/dotfiles",
            "my.user-1/dot_files",
            "git@github.com:user/dotfiles.git",
            "git@gitlab.example.com:group/sub/dotfiles.git",
            "https://github.com/user/dotfiles.git",
            "https://git.example.com:8443/~user/dotfiles",
            "ssh://git@github.com/user/dotfiles.git",
            "ssh://git.example.com:2222/srv/dotfiles.git",
        ] {
            assert!(validate_chezmoi_repo(ok).is_ok(), "{ok}");
        }
        let long = "a".repeat(513);
        for bad in [
            "",
            "-user",
            "--source=/tmp",
            "user repo",
            " user",
            "user\n",
            "user\t/repo",
            "usér",
            "a/b/c",
            "/abs/path",
            "./relative",
            "file:///tmp/repo",
            "http://github.com/user/dotfiles",
            "ext::sh -c touch% /tmp/pwned",
            "ext::sh",
            "fd::3",
            "github.com:user/dotfiles",
            "git@github.com:-oProxyCommand=x",
            "git@-host:repo",
            "git@github.com:",
            "https://github.com",
            "https://-host/repo",
            "https://user@github.com/repo",
            "ssh://-oProxyCommand=x/repo",
            "ssh://git@host:port/repo",
            "$(id)",
            "user;rm",
            long.as_str(),
        ] {
            assert!(validate_chezmoi_repo(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn validates_brew_names() {
        assert!(valid_brew_package("a/b@1"));
        assert!(!valid_brew_package("--oops"));
        for ok in ["jq", "python@3.12", "gtk+3", "tw93/tap/mole", "font-x_y"] {
            assert!(valid_brew_package(ok), "{ok}");
        }
        for bad in [
            "",
            "https://example.com/x.rb",
            "../x",
            "./x.rb",
            "/abs/x",
            "a//b",
            "a/",
            "a:b",
        ] {
            assert!(!valid_brew_package(bad), "{bad}");
        }
    }

    #[test]
    fn validates_brew_taps() {
        for ok in ["tw93/tap", "Homebrew/cask", "user-1/my_repo.x"] {
            assert!(valid_brew_tap(ok), "{ok}");
        }
        for bad in [
            "tw93",
            "/repo",
            "user/",
            "/",
            "a/b/c",
            "../x",
            "-u/repo",
            "https://x/y",
        ] {
            assert!(!valid_brew_tap(bad), "{bad}");
        }
    }

    #[test]
    fn validates_vscode_extensions() {
        for ok in [
            "editorconfig.editorconfig",
            "MS-Python.python",
            "ms-vscode-remote.remote-ssh@0.115.0",
            "pub.ext@1.2.3-insider",
            "pub.ext@prerelease",
            "pub.ext_name.x",
        ] {
            assert!(valid_vscode_extension(ok), "{ok}");
        }
        for bad in [
            "",
            "noname",
            ".name",
            "pub.",
            "pub.ext@",
            "-pub.ext",
            "../../evil.vsix",
            "evil.vsix",
            "evil.VSIX",
            "pub.ext@1.vsix",
            "dir/pub.ext",
            "https://example.com/pub.ext",
        ] {
            assert!(!valid_vscode_extension(bad), "{bad}");
        }
    }

    #[test]
    fn validates_whalebrew_images() {
        for ok in [
            "whalebrew/wget",
            "wget:1.0",
            "localhost:5000/tools/wget:latest",
            "ghcr.io/user/tool@sha256:0123abcd",
        ] {
            assert!(valid_whalebrew_image(ok), "{ok}");
        }
        for bad in ["", "-x", "https://x/y", "../x", "a/../b", "/abs", "a/"] {
            assert!(!valid_whalebrew_image(bad), "{bad}");
        }
    }

    #[test]
    fn validates_mas_ids() {
        assert!(valid_mas_id("497799835"));
        for bad in ["", "Xcode", "4977-99835", "-1", "497799835 "] {
            assert!(!valid_mas_id(bad), "{bad}");
        }
    }
}
