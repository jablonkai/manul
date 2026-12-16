use crate::app::App;
use crate::config::{parse_xcode_version_file, xcode_runtime_key, xcode_version_key};
use crate::projects;
use crate::runner::{have, query};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::{env, fs};

/// One Xcode listed by `xcodes installed`.
#[derive(Debug, PartialEq)]
struct InstalledXcode {
    key: [u32; 3],
    selected: bool,
}

/// Runs the local, read-only `xcodes installed` query.
fn xcodes_installed() -> Result<Vec<InstalledXcode>, String> {
    Ok(parse_xcodes_installed(&query("xcodes", &["installed"])?))
}

/// Parses `xcodes installed` lines such as
/// `16.4 (16F6) (Selected) /Applications/Xcode-16.4.0.app`. Only stable
/// releases count: the version must be directly followed by the `(build)`
/// token, so `16.0 Beta 3 (…)` or `16.0 Release Candidate (…)` never match.
fn parse_xcodes_installed(text: &str) -> Vec<InstalledXcode> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let key = xcode_version_key(parts.next()?)?;
            parts.next()?.starts_with('(').then_some(())?;
            Some(InstalledXcode {
                key,
                selected: line.contains("(Selected)"),
            })
        })
        .collect()
}

/// A runtime's platform and normalized `[major, minor, patch]` version, so
/// `iOS 18.0` and `iOS 18.0.0` compare equal.
type RuntimeKey = (String, [u32; 3]);

/// Normalizes a runtime name such as `iOS 18.0` into a [`RuntimeKey`].
fn runtime_key(name: &str) -> Option<RuntimeKey> {
    xcode_runtime_key(name).map(|(platform, version)| (platform.to_owned(), version))
}

/// Runs `xcodes runtimes` and returns the runtimes it marks as installed or
/// bundled with the selected Xcode.
fn xcodes_installed_runtimes() -> Result<HashSet<RuntimeKey>, String> {
    Ok(parse_xcodes_runtimes(&query("xcodes", &["runtimes"])?))
}

/// Parses `xcodes runtimes` lines such as `iOS 26.0 (Installed)` or
/// `iOS 26.0 (Bundled with selected Xcode)` into normalized installed
/// runtime keys. Names that are not `<Platform> <stable version>` (e.g.
/// betas) are ignored, since configured runtimes are always stable.
fn parse_xcodes_runtimes(text: &str) -> HashSet<RuntimeKey> {
    text.lines()
        .filter_map(|line| {
            let (name, notes) = line.trim().split_once(" (")?;
            if !(notes.contains("Installed") || notes.contains("Bundled")) {
                return None;
            }
            runtime_key(name)
        })
        .collect()
}

/// Largest `.xcode-version` manul reads.
const MAX_XCODE_VERSION_BYTES: u64 = 64;

/// Reads a project `.xcode-version` as data. Missing files yield `None`;
/// symlinks, other non-regular or oversized files and invalid contents are
/// errors (see [`projects::read_capped`]).
fn read_xcode_version_file(path: &Path) -> Result<Option<String>, String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        // `read_capped` refuses a symlink too, but with a less clear error.
        Ok(metadata) if metadata.is_symlink() => {
            return Err(format!(
                "{}: not a regular file (symbolic link)",
                path.display()
            ));
        }
        _ => {}
    }
    projects::read_capped(path, MAX_XCODE_VERSION_BYTES)
        .and_then(|text| parse_xcode_version_file(&text))
        .map(Some)
        .map_err(|e| format!("{}: {e}", path.display()))
}

impl App {
    /// Opt-in Xcode management with xcodes: installs xcodes via Homebrew when
    /// missing, installs the exact configured (or project `.xcode-version`)
    /// Xcode unless `xcodes installed` already lists it, optionally selects
    /// it, then installs the configured simulator runtimes. Only active when
    /// `[xcode].version` is set; `report_unconfigured` records a skip for the
    /// explicit `xcode` step (init stays silent). Each failure is recorded
    /// with xcodes' exit status and later dependent actions are skipped.
    pub(crate) fn xcode(&mut self, report_unconfigured: bool) {
        if self.xcode_done {
            return;
        }
        if self.config.xcode_version.is_empty() {
            if report_unconfigured {
                self.runner
                    .skip("xcode", "no version configured in [xcode].version");
            }
            return;
        }
        self.xcode_done = true;
        if !cfg!(target_os = "macos") {
            self.runner.skip("xcode", "Xcode requires macOS");
            return;
        }
        let version = match self.project_xcode_version() {
            Ok(Some((path, version))) => {
                println!(
                    "using Xcode {version} from {} (overrides [xcode].version {})",
                    path.display(),
                    self.config.xcode_version
                );
                version
            }
            Ok(None) => self.config.xcode_version.clone(),
            Err(e) => {
                self.runner.fail("xcode (.xcode-version)", e);
                return;
            }
        };
        if have("xcodes") {
            self.runner.skip("install xcodes", "already installed");
        } else if !have("brew") && !self.runner.dry_run {
            self.runner.fail(
                "install xcodes",
                "xcodes not installed and Homebrew unavailable",
            );
            return;
        } else if !self
            .runner
            .command("brew install xcodes", "brew", ["install", "xcodes"])
        {
            self.runner.skip(
                format!("xcodes install {version}"),
                "xcodes installation failed",
            );
            return;
        }
        // `xcodes installed` is local and read-only, so it also runs during
        // dry-run (when xcodes exists) to report what would change.
        let installed = if have("xcodes") {
            match xcodes_installed() {
                Ok(installed) => installed,
                Err(e) => {
                    self.runner.fail("xcodes installed", e);
                    return;
                }
            }
        } else {
            Vec::new()
        };
        let wanted = xcode_version_key(&version);
        let current = installed.iter().find(|x| Some(x.key) == wanted);
        let selected = current.is_some_and(|x| x.selected);
        if current.is_some() {
            self.runner
                .skip(format!("xcodes install {version}"), "already installed");
        } else if !self.xcodes_command(
            format!("xcodes install {version}"),
            ["install", version.as_str()],
        ) {
            if self.config.xcode_select {
                self.runner.skip(
                    format!("xcodes select {version}"),
                    "Xcode installation failed",
                );
            }
            if !self.config.xcode_runtimes.is_empty() {
                self.runner
                    .skip("xcodes runtimes install", "Xcode installation failed");
            }
            return;
        }
        if self.config.xcode_select {
            if selected {
                self.runner
                    .skip(format!("xcodes select {version}"), "already selected");
            } else if !self.xcodes_command(
                format!("xcodes select {version}"),
                ["select", version.as_str()],
            ) {
                if !self.config.xcode_runtimes.is_empty() {
                    self.runner
                        .skip("xcodes runtimes install", "Xcode selection failed");
                }
                return;
            }
        }
        let runtimes = self.config.xcode_runtimes.clone();
        if runtimes.is_empty() {
            return;
        }
        // `xcodes runtimes` fetches Apple's runtime list over the network, so
        // dry-run skips it and prints every configured install instead.
        let installed_runtimes = if self.runner.dry_run {
            HashSet::new()
        } else {
            match xcodes_installed_runtimes() {
                Ok(runtimes) => runtimes,
                Err(e) => {
                    self.runner.fail("xcodes runtimes", e);
                    return;
                }
            }
        };
        for runtime in &runtimes {
            let label = format!("xcodes runtimes install {runtime}");
            if runtime_key(runtime).is_some_and(|key| installed_runtimes.contains(&key)) {
                self.runner.skip(label, "already installed");
            } else {
                self.xcodes_command(label, ["runtimes", "install", runtime.as_str()]);
            }
        }
    }
    /// Runs one `xcodes` action and, on failure, annotates the recorded
    /// result with the exit status and the usual causes.
    fn xcodes_command<const N: usize>(&mut self, label: String, args: [&str; N]) -> bool {
        if self.runner.command(label, "xcodes", args) {
            return true;
        }
        let status = self.runner.last_status;
        if let Some(result) = self.runner.results.last_mut() {
            result.detail = format!(
                "xcodes exited with status {status}; check Apple ID sign-in, free disk space, sudo access and macOS/Xcode compatibility in the output above"
            );
        }
        false
    }
    /// The `.xcode-version` of the registered project containing the current
    /// directory, read as untrusted data (never executed): a regular file of
    /// at most 64 bytes holding one exact stable version.
    fn project_xcode_version(&self) -> Result<Option<(PathBuf, String)>, String> {
        let Ok(cwd) = env::current_dir() else {
            return Ok(None);
        };
        let Some(root) = projects::find_root(&cwd) else {
            return Ok(None);
        };
        // An unregistered repository must not choose (and, with `select`,
        // switch to) an Xcode version.
        if !projects::Registry::new(&self.config).contains(&root)? {
            return Ok(None);
        }
        let path = root.join(".xcode-version");
        read_xcode_version_file(&path).map(|v| v.map(|v| (path, v)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_xcodes_installed_stable_versions_only() {
        let text = "15.4 (15F31d) /Applications/Xcode-15.4.0.app\n\
                    16.4 (16F6) (Selected) /Applications/Xcode-16.4.0.app\n\
                    26.0 Beta 3 (17A5276g) /Applications/Xcode-26.0.0-Beta.3.app\n\
                    garbage line\n";
        assert_eq!(
            parse_xcodes_installed(text),
            vec![
                InstalledXcode {
                    key: [15, 4, 0],
                    selected: false,
                },
                InstalledXcode {
                    key: [16, 4, 0],
                    selected: true,
                },
            ]
        );
    }

    #[test]
    fn parses_xcodes_runtimes_installed_markers() {
        let text = "-- iOS --\niOS 17.0\niOS 18.0 (Bundled with selected Xcode)\niOS 26.0 (Installed)\n-- watchOS --\nwatchOS 11.0\n";
        let installed = parse_xcodes_runtimes(text);
        let has = |name: &str| installed.contains(&runtime_key(name).unwrap());
        assert!(has("iOS 18.0"));
        assert!(has("iOS 18.0.0"));
        assert!(has("iOS 26.0"));
        assert!(!has("iOS 17.0"));
        assert!(!has("watchOS 11.0"));
        assert!(!has("watchOS 26.0"));
    }

    #[test]
    fn reads_xcode_version_file_strictly() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".xcode-version");
        assert_eq!(read_xcode_version_file(&path).unwrap(), None);
        fs::write(&path, "16.4\n").unwrap();
        assert_eq!(
            read_xcode_version_file(&path).unwrap(),
            Some("16.4".to_string())
        );
        fs::write(&path, "16.0 Beta 3\n").unwrap();
        assert!(read_xcode_version_file(&path).is_err());
        fs::write(&path, "1".repeat(65)).unwrap();
        assert!(read_xcode_version_file(&path).is_err());
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(read_xcode_version_file(&path).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn xcode_version_file_never_follows_a_symlink_or_blocks_on_a_fifo() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".xcode-version");
        let secret = dir.path().join("secret");
        fs::write(&secret, "hunter2\n").unwrap();
        std::os::unix::fs::symlink(&secret, &path).unwrap();
        let error = read_xcode_version_file(&path).unwrap_err();
        assert!(error.contains("symbolic link"), "{error}");
        assert!(!error.contains("hunter2"), "{error}");

        fs::remove_file(&path).unwrap();
        let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
        let error = read_xcode_version_file(&path).unwrap_err();
        assert!(error.contains("not a regular file"), "{error}");
    }

    #[test]
    fn xcode_version_file_errors_escape_control_characters() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".xcode-version");
        fs::write(&path, "\x1b]0;pwned\x07\x1b[2J\n").unwrap();
        let error = read_xcode_version_file(&path).unwrap_err();
        assert!(error.contains("pwned"), "{error}");
        assert!(!error.contains(char::is_control), "{error:?}");
    }
}
