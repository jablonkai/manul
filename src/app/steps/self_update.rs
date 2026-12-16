use crate::app::App;
use crate::app::download::{
    fetch_bytes_with_status, fetch_text_with_status, is_sha256_hex, sha256_hex,
};
use crate::app::paths::resolve_write_target;
use crate::runner::{have, query};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{env, fs};

/// Private handoff contract after a self-update (not user settings): the
/// guard makes a process resume after the `self` step without updating again,
/// and the marker path is created by the new binary once its startup
/// (config loading and argument validation) has succeeded.
pub(crate) const SELF_UPDATE_GUARD_ENV: &str = "MANUL_SELF_UPDATE_GUARD";

pub(crate) const SELF_UPDATE_MARKER_ENV: &str = "MANUL_SELF_UPDATE_MARKER";

/// Work the parent already did before handing off, carried in the guard
/// value so the resumed process does not repeat it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DoneFlags {
    pub(crate) brew_checked: bool,
    pub(crate) xcode_done: bool,
    pub(crate) chezmoi_done: bool,
}

impl DoneFlags {
    /// The guard value: `1` (all an older manul checks for) followed by the
    /// names of the completed work, comma-separated.
    fn to_guard(self) -> String {
        let mut value = String::from("1");
        for (done, name) in [
            (self.brew_checked, "brew"),
            (self.xcode_done, "xcode"),
            (self.chezmoi_done, "chezmoi"),
        ] {
            if done {
                value.push(',');
                value.push_str(name);
            }
        }
        value
    }

    /// Parses a guard value; unknown names (and an older parent's plain `1`)
    /// are ignored.
    fn from_guard(value: &OsStr) -> Self {
        let mut flags = Self::default();
        for name in value.to_string_lossy().split(',') {
            match name {
                "brew" => flags.brew_checked = true,
                "xcode" => flags.xcode_done = true,
                "chezmoi" => flags.chezmoi_done = true,
                _ => {}
            }
        }
        flags
    }
}

/// The self-update handoff state this process was started with.
pub(crate) struct Handoff {
    /// Resume after the `self` step instead of running it again.
    pub(crate) resuming: bool,
    /// Work the parent already completed (all false unless resuming).
    pub(crate) done: DoneFlags,
    /// Where to signal successful startup to the parent, if anywhere.
    pub(crate) marker: Option<std::ffi::OsString>,
}

/// Reads the private handoff variables and removes them from this process's
/// environment, so they apply only to the one process they were set for and
/// are never inherited by anything it spawns (hooks, scripts, a nested
/// `manul`). Must be called at startup, before any thread is spawned.
pub(crate) fn take_handoff_env() -> Handoff {
    let guard = env::var_os(SELF_UPDATE_GUARD_ENV);
    let resuming = guard.is_some();
    let done = guard
        .as_deref()
        .map(DoneFlags::from_guard)
        .unwrap_or_default();
    let marker = env::var_os(SELF_UPDATE_MARKER_ENV);
    // SAFETY: called first thing in `app::run`, while the process is still
    // single-threaded, so no other thread can read the environment.
    unsafe {
        env::remove_var(SELF_UPDATE_GUARD_ENV);
        env::remove_var(SELF_UPDATE_MARKER_ENV);
    }
    Handoff {
        resuming,
        done,
        marker,
    }
}

/// Creates the startup marker. It must not exist yet (the parent passes a
/// path in a fresh private directory), so an existing file or symlink is
/// never truncated or followed.
pub(crate) fn create_startup_marker(marker: &OsStr) -> Result<(), String> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(marker)
        .map(drop)
        .map_err(|e| format!("error: could not create self-update startup marker: {e}"))
}

/// A stable `MAJOR.MINOR.PATCH` version, ordered numerically per component.
type StableVersion = (u64, u64, u64);

/// Parses a plain `MAJOR.MINOR.PATCH` version (no prefix, pre-release or
/// build suffix). Components are decimal digits without leading zeros, as in
/// SemVer, so `0.10.0` sorts after `0.9.0`.
fn parse_stable_version(text: &str) -> Option<StableVersion> {
    let mut parts = text.split('.');
    let mut next = || {
        let part = parts.next()?;
        let valid = !part.is_empty()
            && part.bytes().all(|b| b.is_ascii_digit())
            && (part == "0" || !part.starts_with('0'));
        if valid { part.parse().ok() } else { None }
    };
    let version = (next()?, next()?, next()?);
    parts.next().is_none().then_some(version)
}

/// Parses a release tag; only `vMAJOR.MINOR.PATCH` is accepted.
fn parse_release_tag(tag: &str) -> Option<StableVersion> {
    parse_stable_version(tag.strip_prefix('v')?)
}

/// Parses a Rust version such as `1.89` (a `rust-version` value) or the
/// `1.89.0` in `rustc 1.89.0 (29483883e 2025-08-04)`; a missing patch is 0 and
/// a pre-release suffix (`1.90.0-nightly`) is ignored.
fn parse_rust_version(text: &str) -> Option<StableVersion> {
    let core = text.split('-').next()?;
    let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
    let major = parts.next()??;
    let minor = parts.next()??;
    let patch = parts.next().unwrap_or(Some(0))?;
    parts.next().is_none().then_some((major, minor, patch))
}

/// Why the local toolchain cannot build manul, when `rustc --version` output
/// reports a version older than `msrv`. Unparsable output is left to cargo.
fn toolchain_too_old(rustc_version: &str, msrv: &str) -> Option<String> {
    let found = rustc_version.split_whitespace().nth(1)?;
    let (have, need) = (parse_rust_version(found)?, parse_rust_version(msrv)?);
    (have < need).then(|| {
        format!(
            "rustc {found} is older than manul's minimum supported Rust {msrv}; \
             run `rustup update stable` and retry"
        )
    })
}

/// The latest stable manul release, from GitHub's latest-release metadata.
#[derive(Debug, PartialEq, Eq)]
struct ManulRelease {
    tag: String,
    version: StableVersion,
}

/// Validates GitHub `releases/latest` metadata: drafts, prereleases and tags
/// other than `vMAJOR.MINOR.PATCH` are rejected.
fn select_manul_release(metadata: &str) -> Result<ManulRelease, String> {
    let value: serde_json::Value = serde_json::from_str(metadata)
        .map_err(|e| format!("invalid manul release metadata: {e}"))?;
    let flag = |key: &str| value.get(key).and_then(serde_json::Value::as_bool);
    if flag("draft") != Some(false) || flag("prerelease") != Some(false) {
        return Err("latest manul release is not a published stable release".into());
    }
    let tag = value
        .get("tag_name")
        .and_then(serde_json::Value::as_str)
        .ok_or("manul release metadata has no tag_name")?;
    let version = parse_release_tag(tag)
        .ok_or_else(|| format!("manul release tag {tag:?} is not vMAJOR.MINOR.PATCH"))?;
    Ok(ManulRelease {
        tag: tag.to_owned(),
        version,
    })
}

/// Returns the release to install, or `None` when `installed` is already as
/// new as (or newer than) the latest stable release.
fn newer_manul_release(
    installed: &str,
    latest: ManulRelease,
) -> Result<Option<ManulRelease>, String> {
    let installed = parse_stable_version(installed)
        .ok_or_else(|| format!("installed manul version {installed:?} is not MAJOR.MINOR.PATCH"))?;
    Ok((latest.version > installed).then_some(latest))
}

const GITHUB_JSON: &str = "Accept: application/vnd.github+json";

/// Why the latest-release metadata could not be read.
#[derive(Debug, PartialEq, Eq)]
enum LookupError {
    /// The endpoint answered 404: the repository is private without access,
    /// does not exist, or has no published release. Skipped with a hint.
    NotAccessible(String),
    /// Any other download or API failure.
    Failed(String),
}

/// The first non-empty `GH_TOKEN` / `GITHUB_TOKEN` (the order `gh` uses).
fn release_token() -> Option<String> {
    ["GH_TOKEN", "GITHUB_TOKEN"]
        .into_iter()
        .find_map(|key| env::var(key).ok().filter(|value| !value.trim().is_empty()))
        .map(|value| value.trim().to_owned())
}

/// Why `gh` has no usable login, or `None` when it failed for another reason:
/// gh exits with 4 when a command needs authentication, and reports HTTP 401
/// for an expired or revoked token.
fn gh_auth_failure(code: Option<i32>, stderr: &str) -> Option<&'static str> {
    if code == Some(4) {
        Some("gh is not logged in")
    } else if stderr.contains("(HTTP 401)") {
        Some("GitHub rejected the gh login (HTTP 401)")
    } else {
        None
    }
}

/// Reads `repos/<repo>/releases/latest`. An authenticated `gh` is tried first
/// (it also honors `GH_TOKEN`). Only when it is missing or has no usable
/// login is the API queried with curl: that path cannot verify build
/// provenance, so any other `gh` failure is an error instead of a silent
/// downgrade. curl sends `GH_TOKEN` /
/// `GITHUB_TOKEN` as an `Authorization` header through curl's stdin config.
/// A token never appears on a command line or in a message. Also returns how
/// the metadata was read, so release assets are downloaded the same way.
fn fetch_release_metadata(repo: &str) -> Result<(String, ReleaseSource), LookupError> {
    let endpoint = format!("repos/{repo}/releases/latest");
    let no_gh = if have("gh") {
        let output = Command::new("gh")
            .args(["api", "-H", GITHUB_JSON, &endpoint])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| LookupError::Failed(format!("could not run gh api: {e}")))?;
        if output.status.success() {
            return String::from_utf8(output.stdout)
                .map(|metadata| (metadata, ReleaseSource::Gh))
                .map_err(|_| {
                    LookupError::Failed("manul release metadata is not valid UTF-8".into())
                });
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("(HTTP 404)") {
            return Err(LookupError::NotAccessible(format!(
                "release metadata for {repo} not accessible via gh (HTTP 404); check that \
                 the repository has a published release and that `gh auth status` shows an \
                 account with access to it"
            )));
        }
        gh_auth_failure(output.status.code(), &stderr).ok_or_else(|| {
            LookupError::Failed(format!(
                "could not read manul release metadata with gh ({}): {}",
                output.status,
                stderr.trim()
            ))
        })?
    } else {
        "gh is not installed"
    };
    let token = release_token();
    let auth = token.as_ref().map(|t| format!("Authorization: Bearer {t}"));
    match fetch_text_with_status(
        &format!("https://api.github.com/{endpoint}"),
        "manul release metadata",
        &[GITHUB_JSON],
        auth.as_deref(),
    ) {
        Ok(metadata) => Ok((metadata, ReleaseSource::Api { no_gh })),
        Err(e) if e.status == Some(404) => Err(LookupError::NotAccessible(if token.is_some() {
            format!(
                "release metadata for {repo} not accessible (HTTP 404); check that \
                 GH_TOKEN/GITHUB_TOKEN can read the repository and that it has a published release"
            )
        } else {
            format!(
                "release metadata for {repo} not accessible (HTTP 404); if the repository is \
                 private, run `gh auth login` or set GH_TOKEN/GITHUB_TOKEN"
            )
        })),
        Err(e) => Err(LookupError::Failed(e.message)),
    }
}

/// How the release metadata was read; its assets are downloaded the same way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReleaseSource {
    /// An authenticated `gh` (`gh release download`).
    Gh,
    /// The GitHub API over curl, with the optional token on curl's stdin,
    /// used because of `no_gh`: gh is missing or has no usable login.
    Api { no_gh: &'static str },
}

/// The release asset published for the platform this binary was built for
/// (the `release.yml` build matrix), or `None` when there is none.
fn platform_asset_name() -> Option<&'static str> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("manul-aarch64-apple-darwin")
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some("manul-x86_64-apple-darwin")
    } else if cfg!(all(
        target_os = "linux",
        target_arch = "x86_64",
        target_env = "gnu"
    )) {
        Some("manul-x86_64-unknown-linux-gnu")
    } else {
        None
    }
}

/// The start of every release asset API URL, followed by `<owner>/<name>`.
const ASSET_API_ROOT: &str = "https://api.github.com/repos/";

/// One release asset: its name and its API URL, which serves the content
/// with `Accept: application/octet-stream` (also for a private repository).
#[derive(Debug, PartialEq, Eq)]
struct ReleaseAsset {
    name: String,
    api_url: String,
}

impl ReleaseAsset {
    /// The `owner/name` in the API URL, spelled as GitHub spells it.
    /// `select_binary_asset` checked it against the configured repository
    /// ignoring case.
    fn canonical_repo(&self) -> Option<&str> {
        let path = self.api_url.get(ASSET_API_ROOT.len()..)?;
        path.split_once("/releases/").map(|(repo, _)| repo)
    }
}

/// A prebuilt manul binary and its published `.sha256` checksum file.
#[derive(Debug, PartialEq, Eq)]
struct BinaryAsset {
    binary: ReleaseAsset,
    checksum: ReleaseAsset,
}

/// Finds the asset `name` and its `<name>.sha256` in release metadata.
/// `None` when either is missing (manul then builds with cargo). An asset
/// whose API URL is not `https://api.github.com/repos/<repo>/releases/assets/<id>`
/// is rejected, so a token is never sent anywhere else.
fn select_binary_asset(
    metadata: &str,
    repo: &str,
    name: &str,
) -> Result<Option<BinaryAsset>, String> {
    let value: serde_json::Value = serde_json::from_str(metadata)
        .map_err(|e| format!("invalid manul release metadata: {e}"))?;
    let Some(assets) = value.get("assets").and_then(serde_json::Value::as_array) else {
        return Ok(None);
    };
    let prefix = format!("{ASSET_API_ROOT}{repo}/releases/assets/").to_ascii_lowercase();
    let find = |wanted: &str| -> Result<Option<ReleaseAsset>, String> {
        let text = |asset: &serde_json::Value, key: &str| {
            asset
                .get(key)
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        };
        let Some(asset) = assets
            .iter()
            .find(|asset| text(asset, "name").as_deref() == Some(wanted))
        else {
            return Ok(None);
        };
        let api_url = text(asset, "url")
            .filter(|url| {
                url.to_ascii_lowercase()
                    .strip_prefix(&prefix)
                    .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
            })
            .ok_or_else(|| format!("release asset {wanted} has no valid API URL"))?;
        Ok(Some(ReleaseAsset {
            name: wanted.to_owned(),
            api_url,
        }))
    };
    Ok(match (find(name)?, find(&format!("{name}.sha256"))?) {
        (Some(binary), Some(checksum)) => Some(BinaryAsset { binary, checksum }),
        _ => None,
    })
}

/// Checks `bytes` against a published `.sha256` file for `name`
/// (`<hex>  <name>` as written by `sha256sum`/`shasum -a 256`, or just the
/// hash).
fn verify_asset_checksum(bytes: &[u8], checksum_file: &str, name: &str) -> Result<(), String> {
    let mut fields = checksum_file.split_whitespace();
    let expected = fields
        .next()
        .filter(|hash| is_sha256_hex(hash))
        .ok_or_else(|| format!("{name}.sha256 does not contain a SHA-256 hash"))?;
    match (fields.next(), fields.next()) {
        (None, _) => {}
        (Some(file), None) if file.strip_prefix('*').unwrap_or(file) == name => {}
        _ => return Err(format!("{name}.sha256 is not a checksum of {name}")),
    }
    let actual = sha256_hex(bytes);
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(format!(
            "{name} checksum mismatch (expected {expected}, got {actual})"
        ))
    }
}

/// Downloads a release binary and its checksum file: with
/// `gh release download` into `dir` when the metadata came from `gh`,
/// otherwise from the asset API URLs with curl, sending `GH_TOKEN` /
/// `GITHUB_TOKEN` through curl's stdin config. Returns the binary's bytes and
/// the checksum file's text.
fn download_binary_asset(
    source: ReleaseSource,
    repo: &str,
    tag: &str,
    asset: &BinaryAsset,
    dir: &Path,
) -> Result<(Vec<u8>, String), String> {
    let (binary, checksum) = (&asset.binary, &asset.checksum);
    match source {
        ReleaseSource::Gh => {
            let output = Command::new("gh")
                .args(["release", "download", tag, "--repo", repo, "--dir"])
                .arg(dir)
                .args(["--pattern", &binary.name, "--pattern", &checksum.name])
                .stdin(Stdio::null())
                .output()
                .map_err(|e| format!("could not run gh release download: {e}"))?;
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Err(format!(
                    "gh release download failed ({}): {}",
                    output.status,
                    stderr.trim()
                ));
            }
            let read = |name: &str| {
                fs::read(dir.join(name)).map_err(|e| format!("could not read {name}: {e}"))
            };
            let text = String::from_utf8(read(&checksum.name)?)
                .map_err(|_| format!("{} is not valid UTF-8", checksum.name))?;
            Ok((read(&binary.name)?, text))
        }
        ReleaseSource::Api { .. } => {
            let token = release_token();
            let auth = token.as_ref().map(|t| format!("Authorization: Bearer {t}"));
            let fetch = |asset: &ReleaseAsset| {
                fetch_bytes_with_status(
                    &asset.api_url,
                    &asset.name,
                    &["Accept: application/octet-stream"],
                    auth.as_deref(),
                )
                .map_err(|e| e.message)
            };
            let text = String::from_utf8(fetch(checksum)?)
                .map_err(|_| format!("{} is not valid UTF-8", checksum.name))?;
            Ok((fetch(binary)?, text))
        }
    }
}

/// How a downloaded release binary's build provenance was established.
#[derive(Debug, PartialEq, Eq)]
enum Provenance {
    /// `gh attestation verify` authenticated the binary against a GitHub
    /// build-provenance attestation of the repository.
    Verified,
    /// No attestation check was possible; the reason is reported.
    Unavailable(String),
}

/// Decides how a provenance check ends. Attestations are signed outside the
/// release (Sigstore, from the release workflow's identity), so they
/// authenticate the binary against someone who can only rewrite release
/// assets. A failed check fails closed, except on a private repository, where
/// `release.yml` cannot publish attestations (they need a public repository
/// or GitHub Enterprise Cloud): there it is reported as unavailable.
/// `private` is `None` when the visibility could not be read, which is
/// treated like a public repository.
fn provenance_outcome(
    name: &str,
    private: Option<bool>,
    verified: Result<(), String>,
) -> Result<Provenance, String> {
    match (verified, private) {
        (Ok(()), _) => Ok(Provenance::Verified),
        (Err(e), Some(true)) => Ok(Provenance::Unavailable(format!(
            "no verified attestation on a private repository ({e})"
        ))),
        (Err(e), _) => Err(format!("{name} build provenance verification failed: {e}")),
    }
}

/// Whether `repo` is private, read with `gh api`; `None` when unknown.
fn repo_is_private(repo: &str) -> Option<bool> {
    let output = Command::new("gh")
        .args([
            "api",
            "-H",
            GITHUB_JSON,
            &format!("repos/{repo}"),
            "--jq",
            ".private",
        ])
        .stdin(Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    match String::from_utf8_lossy(&output.stdout).trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// The workflow whose attestations are accepted for a release of `repo`.
/// `release.yml` is the signer even when `tag.yml` calls it, because the
/// identity of a reusable workflow is its own path.
fn signer_workflow(repo: &str) -> String {
    format!("{repo}/.github/workflows/release.yml")
}

/// Runs `gh attestation verify <binary> --repo <repo> --signer-workflow
/// <repo>/.github/workflows/release.yml`, so an attestation signed by any
/// other workflow of the repository is rejected. gh matches the signer
/// case-sensitively: `repo` must be spelled as on GitHub.
fn gh_attestation_verify(binary: &Path, repo: &str) -> Result<(), String> {
    let output = Command::new("gh")
        .args(["attestation", "verify"])
        .arg(binary)
        .args(["--repo", repo, "--signer-workflow", &signer_workflow(repo)])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("could not run gh attestation verify: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let message = stderr.trim();
    Err(if message.is_empty() {
        format!("gh attestation verify exited with {}", output.status)
    } else {
        message.to_owned()
    })
}

/// Checks the build provenance of the downloaded `binary`, published as
/// `asset`. It needs the authenticated `gh` the release was read with;
/// when the metadata came from the API instead, the check is unavailable and
/// the binary is installed on its SHA-256 alone, as reported.
fn verify_provenance(
    source: ReleaseSource,
    repo: &str,
    binary: &Path,
    asset: &ReleaseAsset,
) -> Result<Provenance, String> {
    if let ReleaseSource::Api { no_gh } = source {
        return Ok(Provenance::Unavailable(no_gh.into()));
    }
    let repo = asset.canonical_repo().unwrap_or(repo);
    let verified = gh_attestation_verify(binary, repo);
    let private = if verified.is_ok() {
        None
    } else {
        repo_is_private(repo)
    };
    provenance_outcome(&asset.name, private, verified)
}

/// Writes a downloaded binary as an executable file `dir/manul`.
fn write_downloaded_binary(bytes: &[u8], dir: &Path) -> Result<PathBuf, String> {
    let path = dir.join("manul");
    fs::write(&path, bytes).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    Ok(path)
}

/// The file an update of `install` replaces: a symlinked install path
/// resolves to its target, so the link itself is preserved and the binary it
/// points to is updated.
fn install_target(install: &Path) -> Result<PathBuf, String> {
    resolve_write_target(install)
        .map_err(|e| format!("cannot resolve symlinked {}: {e}", install.display()))
}

/// Whether the running executable `current` is the installed `install`,
/// comparing symlink-resolved paths (as written when resolution fails).
fn runs_installed(current: &Path, install: &Path) -> bool {
    let resolve = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    resolve(current) == resolve(install)
}

/// The single rollback copy kept next to an installed executable.
fn backup_path(destination: &Path) -> PathBuf {
    let mut name = destination.as_os_str().to_owned();
    name.push(".bak");
    PathBuf::from(name)
}

/// Copies `source` into a temporary file in `dir`, preserving its
/// permissions and syncing it to disk. The file is deleted when the returned
/// path is dropped unless it is persisted.
fn stage_copy(source: &Path, dir: &Path, prefix: &str) -> Result<tempfile::TempPath, String> {
    let mut source_file = fs::File::open(source).map_err(|e| e.to_string())?;
    let mut staged = tempfile::Builder::new()
        .prefix(prefix)
        .tempfile_in(dir)
        .map_err(|e| e.to_string())?;
    std::io::copy(&mut source_file, staged.as_file_mut()).map_err(|e| e.to_string())?;
    staged
        .as_file()
        .set_permissions(
            fs::metadata(source)
                .map_err(|e| e.to_string())?
                .permissions(),
        )
        .map_err(|e| e.to_string())?;
    staged.as_file().sync_all().map_err(|e| e.to_string())?;
    // Close the handle so the staged executable can be run for verification.
    Ok(staged.into_temp_path())
}

/// Runs `binary --version`. A process forked concurrently while the file was
/// still open for writing can briefly hold that descriptor, making exec fail
/// with ETXTBSY, so that is retried briefly.
fn version_output(binary: &Path) -> std::io::Result<std::process::Output> {
    let mut attempts = 0;
    loop {
        match Command::new(binary)
            .arg("--version")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && attempts < 20 => {
                attempts += 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            result => return result,
        }
    }
}

/// The version a manul executable reports via `--version` (`manul X`).
fn manul_version(binary: &Path) -> Result<String, String> {
    let output = version_output(binary).map_err(|e| format!("does not run: {e}"))?;
    let reported = String::from_utf8_lossy(&output.stdout);
    let reported = reported.trim();
    match reported.strip_prefix("manul ") {
        Some(version) if output.status.success() && !version.is_empty() => Ok(version.to_owned()),
        _ => Err(format!(
            "--version reported {reported:?} ({}), expected \"manul <version>\"",
            output.status
        )),
    }
}

/// Checks that a staged executable is a non-empty, executable manul binary
/// reporting `expected_version`.
fn verify_manul_binary(staged: &Path, expected_version: &str) -> Result<(), String> {
    let metadata = fs::metadata(staged).map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err("replacement binary is empty or not a file".to_owned());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            return Err("replacement binary is not executable".to_owned());
        }
    }
    let output =
        version_output(staged).map_err(|e| format!("replacement binary does not run: {e}"))?;
    let reported = String::from_utf8_lossy(&output.stdout);
    let reported = reported.trim();
    if !output.status.success() || reported != format!("manul {expected_version}") {
        return Err(format!(
            "replacement binary reported {reported:?}, expected \"manul {expected_version}\""
        ));
    }
    Ok(())
}

/// Transactionally replaces `destination` with `source`: the replacement is
/// staged next to `destination`, verified, the current executable is copied to
/// the single `<destination>.bak` rollback path, and the replacement is
/// activated with an atomic rename. Temporary files are removed on every path
/// and `destination` is left untouched on any failure. A symlinked
/// `destination` is followed: its target is replaced (and backed up next to
/// the target), the link is kept.
fn install_executable(
    source: &Path,
    destination: &Path,
    verify: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let destination = &install_target(destination)?;
    let parent = destination
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", destination.display()))?;
    let staged = stage_copy(source, parent, ".manul-update-")?;
    verify(&staged)?;
    if destination.exists() {
        let backup = stage_copy(destination, parent, ".manul-backup-")?;
        backup
            .persist(backup_path(destination))
            .map_err(|e| format!("backup failed: {}", e.error))?;
    }
    staged
        .persist(destination)
        .map_err(|e| format!("activation failed: {}", e.error))?;
    Ok(())
}

/// The final exit code once a handed-off process exited with `code`: failures
/// recorded before the handoff still make the invocation fail.
pub(crate) fn combine_exit_code(failed_before: bool, code: i32) -> i32 {
    if failed_before && code == 0 { 1 } else { code }
}

/// What the parent does once the handed-off process exited.
#[derive(Debug, PartialEq, Eq)]
enum HandoffOutcome {
    /// Startup succeeded: keep the new binary and exit with this code.
    Propagate(i32),
    /// The new binary failed before its startup marker: roll back.
    Rollback,
}

fn handoff_outcome(started: bool, code: Option<i32>) -> HandoffOutcome {
    if started {
        // Killed by a signal after startup still counts as a failure.
        HandoffOutcome::Propagate(code.unwrap_or(1))
    } else {
        HandoffOutcome::Rollback
    }
}

/// Runs `command` to completion, retrying briefly while a freshly written
/// executable is still busy (ETXTBSY) from a concurrently forked descriptor.
fn status_retrying_busy(command: &mut Command) -> std::io::Result<std::process::ExitStatus> {
    let mut attempts = 0;
    loop {
        match command.status() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && attempts < 20 => {
                attempts += 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            result => return result,
        }
    }
}

/// Continues this invocation under the freshly installed binary with the same
/// arguments. The child runs with the private guard (it resumes after the
/// `self` step and never updates again) and a private startup-marker path. If
/// it exits without creating the marker, `<install>.bak` is restored and the
/// previous version is run once with the same guard. Returns the exit code to
/// propagate; the marker directory is removed on every path. `done` tells the
/// resumed process which work this one already completed.
pub(crate) fn hand_off_after_self_update(install: &Path, args: &[String], done: DoneFlags) -> i32 {
    let guard = done.to_guard();
    let marker_dir = match tempfile::tempdir() {
        Ok(dir) => dir,
        Err(e) => {
            eprintln!(
                "error: manul was updated but could not restart ({e}); rerun manul to continue"
            );
            return 1;
        }
    };
    let marker = marker_dir.path().join("started");
    println!(
        "\nmanul: restarting the updated binary to continue this run: {}",
        install.display()
    );
    let status = status_retrying_busy(
        Command::new(install)
            .args(args)
            .env(SELF_UPDATE_GUARD_ENV, &guard)
            .env(SELF_UPDATE_MARKER_ENV, &marker),
    );
    let started = marker.exists();
    let code = status.as_ref().ok().and_then(|status| status.code());
    let detail = match &status {
        Ok(status) => status.to_string(),
        Err(e) => e.to_string(),
    };
    drop(marker_dir);
    match handoff_outcome(started, code) {
        HandoffOutcome::Propagate(code) => code,
        HandoffOutcome::Rollback => {
            let backup = backup_path(&install_target(install).unwrap_or_else(|_| install.into()));
            eprintln!(
                "error: updated manul failed to start ({detail}); restoring the previous version from {}",
                backup.display()
            );
            if let Err(e) = restore_backup(install) {
                eprintln!("error: rollback failed: {e}");
                return 1;
            }
            println!("manul: continuing this run with the restored previous version");
            match status_retrying_busy(
                Command::new(install)
                    .args(args)
                    .env(SELF_UPDATE_GUARD_ENV, &guard)
                    .env_remove(SELF_UPDATE_MARKER_ENV),
            ) {
                // The self-update itself failed, so even a clean run of the
                // restored version exits non-zero.
                Ok(status) => status.code().filter(|&code| code != 0).unwrap_or(1),
                Err(e) => {
                    eprintln!("error: could not run the restored manul: {e}");
                    1
                }
            }
        }
    }
}

/// Atomically restores `<install>.bak` over `install`, keeping the backup.
/// A symlinked `install` is followed, matching `install_executable`.
fn restore_backup(install: &Path) -> Result<(), String> {
    let install = &install_target(install)?;
    let parent = install
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", install.display()))?;
    stage_copy(&backup_path(install), parent, ".manul-rollback-")?
        .persist(install)
        .map_err(|e| e.error.to_string())
}

/// `manul self rollback`: restores the `<target>.bak` kept by the last
/// self-update over `install` (following a symlinked install like the
/// update did) and returns the restored version. The backup must exist and
/// report a manul version before anything is replaced, and the restored
/// install must report the same version afterwards. `dry_run` only checks
/// the backup. Returns `(backup, version)`.
pub(crate) fn rollback(install: &Path, dry_run: bool) -> Result<(PathBuf, String), String> {
    let target = install_target(install)?;
    let backup = backup_path(&target);
    if !backup.is_file() {
        return Err(format!(
            "no backup to roll back to: {} does not exist",
            backup.display()
        ));
    }
    let version = manul_version(&backup)
        .map_err(|e| format!("backup {} is not a usable manul: {e}", backup.display()))?;
    if dry_run {
        return Ok((backup, version));
    }
    restore_backup(install).map_err(|e| format!("rollback failed: {e}"))?;
    let restored = manul_version(&target)
        .map_err(|e| format!("restored {} does not verify: {e}", target.display()))?;
    if restored != version {
        return Err(format!(
            "restored {} reports {restored}, expected {version}",
            target.display()
        ));
    }
    Ok((backup, restored))
}

/// `cargo install` arguments building `tag` of `url` into `root`. The root is
/// passed as an `OsStr`, so a non-UTF-8 temp directory cannot panic.
fn cargo_install_args<'a>(url: &'a str, tag: &'a str, root: &'a Path) -> [&'a OsStr; 9] {
    [
        OsStr::new("install"),
        OsStr::new("--git"),
        OsStr::new(url),
        OsStr::new("--tag"),
        OsStr::new(tag),
        OsStr::new("--root"),
        root.as_os_str(),
        OsStr::new("--locked"),
        OsStr::new("--force"),
    ]
}

impl App {
    pub(crate) fn self_update(&mut self) {
        let current = env::current_exe().unwrap_or_default();
        if !runs_installed(&current, &self.config.manul_install_path) {
            self.runner.skip(
                "manul self-update",
                format!(
                    "running {}, not installed {}",
                    current.display(),
                    self.config.manul_install_path.display()
                ),
            );
            return;
        }
        let temp = match tempfile::tempdir() {
            Ok(t) => t,
            Err(e) => {
                self.runner.fail("manul self-update", e.to_string());
                return;
            }
        };
        let asset_name = platform_asset_name();
        // Compare with the latest stable GitHub Release before downloading or
        // building anything. A dry run never touches the network, so it only
        // describes the download, or shows the build command for the
        // (unresolved) latest release tag on a platform without a prebuilt
        // release asset.
        let (tag, asset) = if self.runner.dry_run {
            if let Some(name) = asset_name {
                let detail = format!(
                    "would download {name} from the latest {} release, verify its SHA-256 and \
                     build provenance and install it (built with cargo when the release has no \
                     such asset)",
                    self.config.manul_repo
                );
                self.runner.dry_run_result("install manul", detail);
                return;
            }
            ("<latest-release-tag>".to_owned(), None)
        } else {
            let installed = env!("CARGO_PKG_VERSION");
            let (metadata, source) = match fetch_release_metadata(&self.config.manul_repo) {
                Ok(metadata) => metadata,
                Err(LookupError::NotAccessible(hint)) => {
                    self.runner.skip("manul self-update", hint);
                    return;
                }
                Err(LookupError::Failed(e)) => {
                    self.runner.fail("manul self-update", e);
                    return;
                }
            };
            let newer = select_manul_release(&metadata).and_then(|latest| {
                let tag = latest.tag.clone();
                newer_manul_release(installed, latest).map(|newer| (tag, newer))
            });
            let tag = match newer {
                Ok((_, Some(release))) => {
                    println!("manul {installed} → {}", release.tag);
                    release.tag
                }
                Ok((latest, None)) => {
                    self.runner.skip(
                        "manul self-update",
                        format!("up to date ({installed}; latest release {latest})"),
                    );
                    return;
                }
                Err(e) => {
                    self.runner.fail("manul self-update", e);
                    return;
                }
            };
            let asset = asset_name
                .map(|name| select_binary_asset(&metadata, &self.config.manul_repo, name))
                .transpose();
            match asset {
                Ok(asset) => (tag, asset.flatten().map(|asset| (source, asset))),
                Err(e) => {
                    self.runner.fail("manul self-update", e);
                    return;
                }
            }
        };
        let expected = tag.strip_prefix('v').unwrap_or(&tag).to_owned();
        if let Some((source, asset)) = asset {
            self.install_release_asset(source, &tag, &asset, temp.path(), &expected);
            return;
        }
        if !have("cargo") {
            let reason = match asset_name {
                Some(name) => format!("cargo not installed and release {tag} has no {name} asset"),
                None => {
                    "cargo not installed and no prebuilt release asset for this platform".into()
                }
            };
            self.runner.skip("manul self-update", reason);
            return;
        }
        // cargo would reject an old toolchain too, but only after fetching the
        // repository and with a less direct message.
        if !self.runner.dry_run
            && let Ok(version) = query("rustc", &["--version"])
            && let Some(reason) = toolchain_too_old(&version, env!("CARGO_PKG_RUST_VERSION"))
        {
            self.runner.fail("manul self-update", reason);
            return;
        }
        let url = format!("https://github.com/{}.git", self.config.manul_repo);
        if self.runner.command(
            format!("build manul {tag}"),
            "cargo",
            cargo_install_args(&url, &tag, temp.path()),
        ) && !self.runner.dry_run
        {
            let built = temp.path().join("bin/manul");
            match install_executable(&built, &self.config.manul_install_path, |staged| {
                verify_manul_binary(staged, &expected)
            }) {
                Ok(()) => self.self_updated = true,
                Err(e) => self
                    .runner
                    .fail("manul self-update", format!("install failed: {e}")),
            }
        }
    }

    /// Downloads the prebuilt release binary, verifies it against the
    /// published SHA-256 and its build-provenance attestation, and installs
    /// it through the same staged, verified and backed-up replacement as a
    /// cargo build.
    fn install_release_asset(
        &mut self,
        source: ReleaseSource,
        tag: &str,
        asset: &BinaryAsset,
        dir: &Path,
        expected: &str,
    ) {
        let name = &asset.binary.name;
        println!("downloading release asset {name} ({tag})");
        if let ReleaseSource::Api { no_gh } = source {
            self.runner.warn(format!(
                "{no_gh}: the build provenance of {name} cannot be verified, only its SHA-256; \
                 run `gh auth login` to enable the check"
            ));
        }
        let repo = &self.config.manul_repo;
        let result = download_binary_asset(source, repo, tag, asset, dir)
            .and_then(|(bytes, checksum)| {
                verify_asset_checksum(&bytes, &checksum, name)?;
                write_downloaded_binary(&bytes, dir)
            })
            .and_then(|downloaded| {
                let provenance = verify_provenance(source, repo, &downloaded, &asset.binary)?;
                install_executable(&downloaded, &self.config.manul_install_path, |staged| {
                    verify_manul_binary(staged, expected)
                })
                .map_err(|e| format!("install failed: {e}"))?;
                Ok(provenance)
            });
        match result {
            Ok(provenance) => {
                self.self_updated = true;
                let label = format!("install manul {tag}");
                let detail = match provenance {
                    Provenance::Verified => {
                        format!("release asset {name}, SHA-256 and build provenance verified")
                    }
                    Provenance::Unavailable(reason) => format!(
                        "release asset {name}, SHA-256 verified; build provenance not verified: \
                         {reason}"
                    ),
                };
                self.runner.ok(label, detail);
            }
            Err(e) => self.runner.fail("manul self-update", e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    #[test]
    fn done_flags_round_trip_through_the_guard_value() {
        let none = DoneFlags::default();
        assert_eq!(none.to_guard(), "1");
        assert_eq!(DoneFlags::from_guard(OsStr::new("1")), none);
        let all = DoneFlags {
            brew_checked: true,
            xcode_done: true,
            chezmoi_done: true,
        };
        assert_eq!(all.to_guard(), "1,brew,xcode,chezmoi");
        assert_eq!(DoneFlags::from_guard(OsStr::new(&all.to_guard())), all);
        let chezmoi = DoneFlags {
            chezmoi_done: true,
            ..none
        };
        assert_eq!(
            DoneFlags::from_guard(OsStr::new("1,chezmoi,future")),
            chezmoi
        );
    }

    #[test]
    fn rust_versions_parse_with_optional_patch_and_suffix() {
        assert_eq!(parse_rust_version("1.89"), Some((1, 89, 0)));
        assert_eq!(parse_rust_version("1.89.2"), Some((1, 89, 2)));
        assert_eq!(parse_rust_version("1.90.0-nightly"), Some((1, 90, 0)));
        assert_eq!(parse_rust_version("1"), None);
        assert_eq!(parse_rust_version("1.x"), None);
        assert_eq!(parse_rust_version("1.2.3.4"), None);
    }

    #[test]
    fn toolchain_check_rejects_only_older_rustc() {
        let old = toolchain_too_old("rustc 1.88.0 (6b00bc388 2025-06-23)\n", "1.89").unwrap();
        assert!(old.contains("rustc 1.88.0 is older than"), "{old}");
        assert!(old.contains("rustup update"), "{old}");
        assert_eq!(
            toolchain_too_old("rustc 1.89.0 (29483883e 2025-08-04)", "1.89"),
            None
        );
        assert_eq!(
            toolchain_too_old("rustc 1.95.0-nightly (abc 2026-01-01)", "1.89"),
            None
        );
        assert_eq!(toolchain_too_old("garbage", "1.89"), None);
    }

    #[cfg(unix)]
    #[test]
    fn cargo_install_root_keeps_a_non_utf8_path() {
        use std::os::unix::ffi::OsStrExt;
        let root = Path::new(OsStr::from_bytes(b"/tmp/\xff/manul"));
        let args = cargo_install_args("https://github.com/o/r.git", "v1.2.3", root);
        let at = args.iter().position(|a| *a == "--root").unwrap();
        assert_eq!(args[at + 1], root.as_os_str());
        assert_eq!(args[at - 1], "v1.2.3");
    }

    #[test]
    fn release_tags_accept_only_stable_semver() {
        assert_eq!(parse_release_tag("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_release_tag("v0.10.120"), Some((0, 10, 120)));
        for tag in [
            "1.2.3",
            "V1.2.3",
            "v1.2",
            "v1.2.3.4",
            "v1.2.3-rc.1",
            "v1.2.3+build",
            "v01.2.3",
            "v1..3",
            "v1.2.x",
            "v+1.2.3",
            "v1.2.3 ",
            "",
        ] {
            assert_eq!(parse_release_tag(tag), None, "{tag:?}");
        }
        assert!(parse_stable_version(env!("CARGO_PKG_VERSION")).is_some());
    }

    #[test]
    fn stable_versions_compare_numerically() {
        let v = |s| parse_stable_version(s).unwrap();
        assert!(v("0.10.0") > v("0.9.9"));
        assert!(v("0.3.10") > v("0.3.9"));
        assert!(v("10.0.0") > v("9.99.99"));
        assert!(v("1.0.0") == v("1.0.0"));
    }

    fn manul_release(tag: &str) -> ManulRelease {
        ManulRelease {
            tag: tag.into(),
            version: parse_release_tag(tag).unwrap(),
        }
    }

    #[test]
    fn newer_release_is_selected_only_when_strictly_newer() {
        let newer = |installed, tag| newer_manul_release(installed, manul_release(tag)).unwrap();
        assert_eq!(newer("0.3.9", "v0.3.10"), Some(manul_release("v0.3.10")));
        assert_eq!(newer("0.3.9", "v0.3.9"), None);
        assert_eq!(newer("0.10.0", "v0.9.0"), None);
        assert!(newer_manul_release("0.3.9-dev", manul_release("v1.0.0")).is_err());
    }

    #[test]
    fn manul_release_metadata_is_validated() {
        let meta = |tag: &str, draft: bool, pre: bool| {
            format!(r#"{{"tag_name":"{tag}","draft":{draft},"prerelease":{pre},"assets":[]}}"#)
        };
        assert_eq!(
            select_manul_release(&meta("v1.20.3", false, false)).unwrap(),
            manul_release("v1.20.3")
        );
        assert!(select_manul_release(&meta("v1.2.3", true, false)).is_err());
        assert!(select_manul_release(&meta("v1.2.3", false, true)).is_err());
        assert!(select_manul_release(&meta("v1.2.3-rc.1", false, false)).is_err());
        assert!(select_manul_release(&meta("latest", false, false)).is_err());
        for bad in [
            "",
            "not json",
            "[]",
            r#"{"message":"Not Found"}"#,
            r#"{"tag_name":"v1.2.3"}"#,
            r#"{"tag_name":1,"draft":false,"prerelease":false}"#,
        ] {
            assert!(select_manul_release(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn platform_asset_matches_the_release_build_matrix() {
        if let Some(name) = platform_asset_name() {
            assert!(
                [
                    "manul-aarch64-apple-darwin",
                    "manul-x86_64-apple-darwin",
                    "manul-x86_64-unknown-linux-gnu"
                ]
                .contains(&name)
            );
        }
    }

    #[test]
    fn binary_asset_needs_the_binary_and_its_checksum_with_api_urls() {
        let api = "https://api.github.com/repos/o/r/releases/assets";
        let meta = |assets: &str| format!(r#"{{"tag_name":"v1.2.3","assets":[{assets}]}}"#);
        let asset = |name: &str, url: &str| format!(r#"{{"name":"{name}","url":"{url}"}}"#);
        let both = meta(&format!(
            "{},{},{}",
            asset("manul-x", &format!("{api}/1")),
            asset("other", "https://example.com/evil"),
            asset("manul-x.sha256", &format!("{api}/22"))
        ));
        assert_eq!(
            select_binary_asset(&both, "O/R", "manul-x").unwrap(),
            Some(BinaryAsset {
                binary: ReleaseAsset {
                    name: "manul-x".into(),
                    api_url: format!("{api}/1"),
                },
                checksum: ReleaseAsset {
                    name: "manul-x.sha256".into(),
                    api_url: format!("{api}/22"),
                },
            })
        );
        let only_binary = meta(&asset("manul-x", &format!("{api}/1")));
        assert_eq!(
            select_binary_asset(&only_binary, "o/r", "manul-x").unwrap(),
            None
        );
        assert_eq!(
            select_binary_asset(&meta(""), "o/r", "manul-x").unwrap(),
            None
        );
        assert_eq!(select_binary_asset("{}", "o/r", "manul-x").unwrap(), None);
        for url in [
            "https://example.com/repos/o/r/releases/assets/1",
            "https://api.github.com/repos/o/other/releases/assets/1",
            "http://api.github.com/repos/o/r/releases/assets/1",
            "https://api.github.com/repos/o/r/releases/assets/1?x=y",
            "https://api.github.com/repos/o/r/releases/assets/",
        ] {
            let bad = meta(&format!(
                "{},{}",
                asset("manul-x", url),
                asset("manul-x.sha256", &format!("{api}/2"))
            ));
            assert!(
                select_binary_asset(&bad, "o/r", "manul-x").is_err(),
                "{url}"
            );
        }
    }

    #[test]
    fn asset_checksum_must_match_the_published_file() {
        use sha2::{Digest, Sha256};
        let hash = format!("{:x}", Sha256::digest(b"binary"));
        for file in [
            format!("{hash}  manul-x\n"),
            format!("{hash} *manul-x"),
            hash.to_ascii_uppercase(),
        ] {
            assert!(
                verify_asset_checksum(b"binary", &file, "manul-x").is_ok(),
                "{file}"
            );
        }
        let err =
            verify_asset_checksum(b"tampered", &format!("{hash}  manul-x"), "manul-x").unwrap_err();
        assert!(err.contains("checksum mismatch"), "{err}");
        for file in [
            String::new(),
            "abc  manul-x".into(),
            format!("{hash}  manul-y"),
            format!("{hash}  manul-x extra"),
        ] {
            assert!(
                verify_asset_checksum(b"binary", &file, "manul-x").is_err(),
                "{file}"
            );
        }
    }

    #[test]
    fn provenance_failure_fails_closed_unless_the_repository_is_private() {
        assert_eq!(
            provenance_outcome("manul-x", None, Ok(())),
            Ok(Provenance::Verified)
        );
        for private in [Some(false), None] {
            let err =
                provenance_outcome("manul-x", private, Err("no attestations".into())).unwrap_err();
            assert!(
                err.contains("manul-x build provenance verification failed: no attestations"),
                "{err}"
            );
        }
        assert!(matches!(
            provenance_outcome("manul-x", Some(true), Err("no attestations".into())),
            Ok(Provenance::Unavailable(reason)) if reason.contains("private repository")
        ));
    }

    #[test]
    fn signer_workflow_uses_the_repository_spelling_of_github() {
        let api_url = "https://api.github.com/repos/Own/Re.po/releases/assets/1";
        let metadata = format!(
            r#"{{"assets":[{{"name":"manul-x","url":"{api_url}"}},
                {{"name":"manul-x.sha256","url":"{api_url}"}}]}}"#
        );
        let asset = select_binary_asset(&metadata, "own/re.po", "manul-x")
            .unwrap()
            .unwrap();
        assert_eq!(asset.binary.canonical_repo(), Some("Own/Re.po"));
        assert_eq!(
            signer_workflow("Own/Re.po"),
            "Own/Re.po/.github/workflows/release.yml"
        );
    }

    #[test]
    fn provenance_is_unavailable_without_an_authenticated_gh() {
        let asset = ReleaseAsset {
            name: "manul-x".into(),
            api_url: "https://api.github.com/repos/o/r/releases/assets/1".into(),
        };
        assert!(matches!(
            verify_provenance(
                ReleaseSource::Api { no_gh: "gh is not installed" },
                "o/r",
                Path::new("/nonexistent"),
                &asset
            ),
            Ok(Provenance::Unavailable(reason)) if reason == "gh is not installed"
        ));
    }

    #[test]
    fn only_a_missing_or_rejected_gh_login_is_an_auth_failure() {
        assert!(gh_auth_failure(Some(4), "To get started with GitHub CLI").is_some());
        assert!(gh_auth_failure(Some(1), "gh: Bad credentials (HTTP 401)").is_some());
        for (code, stderr) in [
            (Some(1), "gh: Server Error (HTTP 502)"),
            (Some(1), "gh: API rate limit exceeded (HTTP 403)"),
            (Some(1), "error connecting to api.github.com"),
            (Some(2), ""),
            (None, ""),
        ] {
            assert_eq!(gh_auth_failure(code, stderr), None, "{code:?} {stderr}");
        }
    }

    #[cfg(unix)]
    fn write_script(path: &Path, body: &str) {
        fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn dir_entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[cfg(unix)]
    #[test]
    fn executable_replacement_uses_a_new_inode_and_preserves_permissions() {
        let src = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let source = src.path().join("manul");
        let destination = dir.path().join("manul");
        write_script(&source, "echo 'manul 9.9.9'");
        write_script(&destination, "echo 'manul 1.0.0'");
        let old = fs::read(&destination).unwrap();
        let old_inode = fs::metadata(&destination).unwrap().ino();

        install_executable(&source, &destination, |p| verify_manul_binary(p, "9.9.9")).unwrap();

        let metadata = fs::metadata(&destination).unwrap();
        assert_eq!(fs::read(&destination).unwrap(), fs::read(&source).unwrap());
        assert_eq!(metadata.permissions().mode() & 0o777, 0o755);
        assert_ne!(metadata.ino(), old_inode);
        assert_eq!(fs::read(backup_path(&destination)).unwrap(), old);
        assert_eq!(dir_entries(dir.path()), ["manul", "manul.bak"]);
    }

    #[test]
    fn handoff_rolls_back_only_without_the_startup_marker() {
        assert_eq!(handoff_outcome(false, Some(0)), HandoffOutcome::Rollback);
        assert_eq!(handoff_outcome(false, Some(2)), HandoffOutcome::Rollback);
        assert_eq!(handoff_outcome(false, None), HandoffOutcome::Rollback);
        assert_eq!(handoff_outcome(true, Some(0)), HandoffOutcome::Propagate(0));
        assert_eq!(handoff_outcome(true, Some(7)), HandoffOutcome::Propagate(7));
        assert_eq!(handoff_outcome(true, None), HandoffOutcome::Propagate(1));
        assert_eq!(combine_exit_code(false, 0), 0);
        assert_eq!(combine_exit_code(true, 0), 1);
        assert_eq!(combine_exit_code(true, 7), 7);
        assert_eq!(combine_exit_code(false, 7), 7);
    }

    #[test]
    fn restoring_the_backup_replaces_the_install_and_keeps_the_backup() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("manul");
        fs::write(&install, "new").unwrap();
        assert!(restore_backup(&install).is_err());
        assert_eq!(fs::read_to_string(&install).unwrap(), "new");
        fs::write(backup_path(&install), "old").unwrap();
        restore_backup(&install).unwrap();
        assert_eq!(fs::read_to_string(&install).unwrap(), "old");
        assert_eq!(fs::read_to_string(backup_path(&install)).unwrap(), "old");
        assert_eq!(dir_entries(dir.path()), ["manul", "manul.bak"]);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_install_path_updates_its_target_and_keeps_the_link() {
        use std::os::unix::fs::symlink;
        let src = tempfile::tempdir().unwrap();
        let real = tempfile::tempdir().unwrap();
        let links = tempfile::tempdir().unwrap();
        let target = real.path().join("manul");
        let link = links.path().join("manul");
        write_script(&target, "echo 'manul 1.0.0'");
        symlink(&target, &link).unwrap();
        let old = fs::read(&target).unwrap();
        let source = src.path().join("manul");
        write_script(&source, "echo 'manul 2.0.0'");

        install_executable(&source, &link, |p| verify_manul_binary(p, "2.0.0")).unwrap();

        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_link(&link).unwrap(), target);
        assert_eq!(fs::read(&target).unwrap(), fs::read(&source).unwrap());
        assert_eq!(fs::read(backup_path(&target)).unwrap(), old);
        assert_eq!(dir_entries(links.path()), ["manul"]);
        assert_eq!(dir_entries(real.path()), ["manul", "manul.bak"]);

        restore_backup(&link).unwrap();
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read(&target).unwrap(), old);
        assert_eq!(dir_entries(links.path()), ["manul"]);
    }

    #[cfg(unix)]
    #[test]
    fn running_executable_matches_a_symlinked_install_path() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("real");
        let link = dir.path().join("link");
        let other = dir.path().join("other");
        fs::write(&target, "x").unwrap();
        fs::write(&other, "y").unwrap();
        symlink(&target, &link).unwrap();
        assert!(runs_installed(&target, &link));
        assert!(runs_installed(&link, &target));
        assert!(runs_installed(&link, &link));
        assert!(!runs_installed(&other, &link));
        let missing = dir.path().join("missing");
        assert!(runs_installed(&missing, &missing));
        assert!(!runs_installed(&target, &missing));
    }

    #[cfg(unix)]
    #[test]
    fn dangling_symlinked_install_path_fails_without_replacing_the_link() {
        use std::os::unix::fs::symlink;
        let src = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("manul");
        symlink(dir.path().join("gone"), &link).unwrap();
        let source = src.path().join("manul");
        write_script(&source, "echo 'manul 2.0.0'");
        let err = install_executable(&source, &link, |_| Ok(())).unwrap_err();
        assert!(err.contains("symlinked"), "{err}");
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(dir_entries(dir.path()), ["manul"]);
    }

    #[cfg(unix)]
    #[test]
    fn handoff_fails_without_rerunning_when_the_rollback_itself_fails() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("manul");
        let log = dir.path().join("runs.log");
        // Never creates the startup marker, and there is no `.bak` to restore.
        write_script(&install, &format!("echo run >> '{}'", log.display()));
        let new = fs::read(&install).unwrap();

        assert_eq!(
            hand_off_after_self_update(&install, &[], DoneFlags::default()),
            1
        );
        assert_eq!(fs::read_to_string(&log).unwrap(), "run\n");
        assert_eq!(fs::read(&install).unwrap(), new);
        assert_eq!(dir_entries(dir.path()), ["manul", "runs.log"]);
    }

    #[cfg(unix)]
    #[test]
    fn handoff_rolls_back_when_the_new_binary_cannot_be_spawned() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("manul");
        let log = dir.path().join("runs.log");
        // The "updated" binary is not executable, so spawning it fails.
        fs::write(&install, "not a program").unwrap();
        write_script(
            &backup_path(&install),
            &format!(
                "echo \"previous $MANUL_SELF_UPDATE_GUARD\" >> '{}'",
                log.display()
            ),
        );

        // The restored version ran once under the guard; a clean exit still
        // fails because the self-update did.
        assert_eq!(
            hand_off_after_self_update(&install, &[], DoneFlags::default()),
            1
        );
        assert_eq!(fs::read_to_string(&log).unwrap(), "previous 1\n");
        assert_eq!(
            fs::read(&install).unwrap(),
            fs::read(backup_path(&install)).unwrap()
        );
    }

    #[cfg(unix)]
    #[test]
    fn handoff_reports_a_restored_binary_that_cannot_be_spawned() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("manul");
        write_script(&install, "exit 0");
        // Restoring preserves the backup's permissions, so the restored file
        // is not executable and the second spawn fails.
        fs::write(backup_path(&install), "not a program").unwrap();
        fs::set_permissions(backup_path(&install), fs::Permissions::from_mode(0o644)).unwrap();

        assert_eq!(
            hand_off_after_self_update(&install, &[], DoneFlags::default()),
            1
        );
        assert_eq!(fs::read_to_string(&install).unwrap(), "not a program");
        assert_eq!(dir_entries(dir.path()), ["manul", "manul.bak"]);
    }

    #[cfg(unix)]
    #[test]
    fn executable_replacement_keeps_exactly_one_backup_of_the_previous_version() {
        let src = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("manul");
        write_script(&destination, "echo 'manul 1.0.0'");
        for version in ["1.0.1", "1.0.2"] {
            let source = src.path().join(version);
            write_script(&source, &format!("echo 'manul {version}'"));
            install_executable(&source, &destination, |p| verify_manul_binary(p, version)).unwrap();
        }
        assert!(
            String::from_utf8(fs::read(&destination).unwrap())
                .unwrap()
                .contains("manul 1.0.2")
        );
        assert!(
            String::from_utf8(fs::read(backup_path(&destination)).unwrap())
                .unwrap()
                .contains("manul 1.0.1")
        );
        assert_eq!(dir_entries(dir.path()), ["manul", "manul.bak"]);
    }

    #[cfg(unix)]
    #[test]
    fn failed_verification_leaves_the_installed_executable_and_backup_untouched() {
        let src = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("manul");
        write_script(&destination, "echo 'manul 1.0.0'");
        fs::write(backup_path(&destination), b"previous backup").unwrap();
        let old = fs::read(&destination).unwrap();
        let old_inode = fs::metadata(&destination).unwrap().ino();
        let cases: [(&str, &[u8], u32); 5] = [
            ("empty", b"", 0o755),
            ("not-executable", b"#!/bin/sh\necho 'manul 2.0.0'\n", 0o644),
            ("failing", b"#!/bin/sh\nexit 1\n", 0o755),
            ("wrong-version", b"#!/bin/sh\necho 'manul 1.9.9'\n", 0o755),
            ("not-manul", b"#!/bin/sh\necho 'other 2.0.0'\n", 0o755),
        ];
        for (name, body, mode) in cases {
            let source = src.path().join(name);
            fs::write(&source, body).unwrap();
            fs::set_permissions(&source, fs::Permissions::from_mode(mode)).unwrap();
            let result =
                install_executable(&source, &destination, |p| verify_manul_binary(p, "2.0.0"));
            assert!(result.is_err(), "{name} was installed");
            assert_eq!(fs::read(&destination).unwrap(), old, "{name}");
            assert_eq!(fs::metadata(&destination).unwrap().ino(), old_inode);
            assert_eq!(
                fs::read(backup_path(&destination)).unwrap(),
                b"previous backup"
            );
            assert_eq!(dir_entries(dir.path()), ["manul", "manul.bak"], "{name}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn failed_staging_leaves_the_installed_executable_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("manul");
        write_script(&destination, "echo 'manul 1.0.0'");
        let old = fs::read(&destination).unwrap();
        let missing = dir.path().join("missing");
        assert!(install_executable(&missing, &destination, |_| Ok(())).is_err());
        assert_eq!(fs::read(&destination).unwrap(), old);
        assert_eq!(dir_entries(dir.path()), ["manul"]);
    }

    #[cfg(unix)]
    #[test]
    fn failed_backup_or_activation_cleans_temporary_files_and_keeps_the_install() {
        let src = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        // A directory at the install path cannot be replaced by a rename.
        let destination = dir.path().join("manul");
        fs::create_dir(&destination).unwrap();
        fs::write(destination.join("keep"), b"x").unwrap();
        let source = src.path().join("manul");
        write_script(&source, "echo 'manul 2.0.0'");
        assert!(install_executable(&source, &destination, |_| Ok(())).is_err());
        assert!(destination.join("keep").exists());
        assert!(
            dir_entries(dir.path())
                .iter()
                .all(|n| !n.starts_with(".manul-"))
        );
    }
}
