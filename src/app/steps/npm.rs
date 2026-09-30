use crate::app::App;
use crate::app::paths::{find_in_path, resolves_into};
use crate::app::steps::reinstall_needed;
use crate::config::npm_package_name;
use crate::runner::{have, query};
use std::path::{Path, PathBuf};
use std::{env, fs};

/// Runs the read-only `npm root --global` query (also during dry-run) and
/// returns the global `node_modules` directory.
fn npm_global_root() -> Result<PathBuf, String> {
    let root = query("npm", &["root", "--global"])?.trim().to_owned();
    if root.is_empty() || !Path::new(&root).is_absolute() {
        return Err(format!("unexpected global root '{root}'"));
    }
    Ok(PathBuf::from(root))
}

/// Executable names a global npm package provides: the `bin` entries of its
/// installed `package.json`, or — when it is not installed (or declares no
/// usable `bin`) — a best-effort guess from the package name
/// (`name`, and `scope-name` / `name` for `@scope/name`).
fn npm_executables(name: &str, package_dir: &Path) -> Vec<String> {
    let simple = |s: &str| {
        !s.is_empty()
            && !s.starts_with('.')
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    };
    let unscoped = name.rsplit('/').next().unwrap_or(name);
    let from_manifest = fs::read_to_string(package_dir.join("package.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|value| match value.get("bin")? {
            serde_json::Value::String(_) => Some(vec![unscoped.to_owned()]),
            serde_json::Value::Object(map) => Some(map.keys().cloned().collect()),
            _ => None,
        })
        .unwrap_or_default();
    let mut exes: Vec<String> = from_manifest.into_iter().filter(|e| simple(e)).collect();
    if exes.is_empty() {
        if let Some((scope, pkg)) = name.strip_prefix('@').and_then(|n| n.split_once('/')) {
            exes.push(format!("{scope}-{pkg}"));
        }
        exes.push(unscoped.to_owned());
        exes.retain(|e| simple(e));
    }
    exes
}

/// The exact version a validated `[npm].tools` spec pins (`name@1.2.3`, also
/// written `=1.2.3` or `v1.2.3`; build metadata ignored), or `None` for
/// unpinned specs, ranges and dist-tags, which are never compared.
fn npm_exact_pin<'a>(spec: &'a str, name: &str) -> Option<&'a str> {
    let version = spec.get(name.len()..)?.strip_prefix('@')?;
    let version = version.strip_prefix('=').unwrap_or(version);
    let version = version.strip_prefix('v').unwrap_or(version);
    let version = version
        .split_once('+')
        .map_or(version, |(version, _)| version);
    let (release, pre) = match version.split_once('-') {
        Some((release, pre)) => (release, Some(pre)),
        None => (version, None),
    };
    let release_ok = release.split('.').count() == 3
        && release
            .split('.')
            .all(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    let pre_ok = pre.is_none_or(|pre| {
        pre.split('.')
            .all(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
    });
    (release_ok && pre_ok).then_some(version)
}

/// The `version` of an installed global package's `package.json` without
/// build metadata, or `None` when it cannot be read.
fn npm_installed_version(package_dir: &Path) -> Option<String> {
    let text = fs::read_to_string(package_dir.join("package.json")).ok()?;
    let value = serde_json::from_str::<serde_json::Value>(&text).ok()?;
    let version = value.get("version")?.as_str()?;
    Some(
        version
            .split_once('+')
            .map_or(version, |(v, _)| v)
            .to_owned(),
    )
}

/// Classifies who owns the executable at `path`: `None` when it resolves
/// into npm's global `node_modules` (`npm_root`, canonicalized), otherwise
/// a short owner description such as `Homebrew`.
fn npm_foreign_owner(path: &Path, npm_root: &Path) -> Option<String> {
    if resolves_into(path, &[npm_root.to_path_buf()], &[]) {
        return None;
    }
    let brew_prefixes: Vec<PathBuf> = env::var_os("HOMEBREW_PREFIX")
        .map(PathBuf::from)
        .into_iter()
        .chain(["/opt/homebrew", "/home/linuxbrew/.linuxbrew"].map(PathBuf::from))
        .collect();
    let homebrew = resolves_into(path, &brew_prefixes, &[&["Cellar"], &["Caskroom"]]);
    Some(if homebrew {
        "Homebrew".to_owned()
    } else {
        "another package manager".to_owned()
    })
}

impl App {
    /// Installs missing `[npm].tools` packages and, when `update` is set,
    /// re-resolves installed ones with `npm install -g <spec>` one by one, so
    /// scoped names and version specs are preserved and unrelated global
    /// packages are never touched (no blanket `npm update -g`). Without
    /// `update`, an installed package is still reinstalled when its spec pins
    /// an exact version that differs from the installed one. A missing
    /// package whose executable is already provided by another package
    /// manager (e.g. Homebrew) is skipped with a warning instead of being
    /// installed on top of it.
    pub(crate) fn npm_tools(&mut self, update: bool) {
        let tools = self.config.npm_tools.clone();
        if !have("npm") {
            self.runner.skip("npm tools", "npm not installed");
            return;
        }
        if tools.is_empty() {
            self.runner
                .skip("npm tools", "no tools configured in [npm].tools");
            return;
        }
        let root = match npm_global_root() {
            Ok(root) => root,
            Err(e) => {
                self.runner.fail("npm root -g", e);
                return;
            }
        };
        let npm_root = fs::canonicalize(&root).unwrap_or_else(|_| root.clone());
        for spec in &tools {
            let Some(name) = npm_package_name(spec) else {
                self.runner
                    .fail(format!("npm {spec}"), "invalid npm package spec");
                continue;
            };
            let package_dir = root.join(name);
            let installed = package_dir.join("package.json").is_file();
            let pin_changed = installed
                && reinstall_needed(
                    npm_exact_pin(spec, name),
                    npm_installed_version(&package_dir).as_deref(),
                );
            let foreign = npm_executables(name, &package_dir)
                .into_iter()
                .find_map(|exe| {
                    let path = find_in_path(&exe)?;
                    npm_foreign_owner(&path, &npm_root).map(|owner| (exe, path, owner))
                });
            let install_label = format!("npm install {name} ({spec})");
            match (installed, foreign) {
                (false, Some((exe, path, owner))) => {
                    self.runner.skip(
                        install_label,
                        format!(
                            "warning: '{exe}' is already provided by {owner} ({}); not installing {name} with npm",
                            path.display()
                        ),
                    );
                }
                (true, _) if !update && !pin_changed => {
                    self.runner.skip(install_label, "already installed");
                }
                (installed, foreign) => {
                    if let Some((exe, path, owner)) = foreign {
                        self.runner.warn(format!(
                            "'{exe}' resolves to {} owned by {owner}, shadowing or conflicting with npm's {name}",
                            path.display()
                        ));
                    }
                    let label = if installed && update {
                        format!("npm update {name} ({spec})")
                    } else {
                        install_label
                    };
                    self.runner
                        .command(label, "npm", ["install", "--global", spec.as_str()]);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn npm_executables_prefer_manifest_bins() {
        let dir = tempfile::tempdir().unwrap();
        let pkg = dir.path().join("@playwright/cli");
        fs::create_dir_all(&pkg).unwrap();
        assert_eq!(
            npm_executables("@playwright/cli", &pkg),
            ["playwright-cli", "cli"]
        );
        fs::write(
            pkg.join("package.json"),
            r#"{"bin":{"playwright-cli":"x.js","../evil":"y.js"}}"#,
        )
        .unwrap();
        assert_eq!(npm_executables("@playwright/cli", &pkg), ["playwright-cli"]);
        let plain = dir.path().join("ctx7");
        fs::create_dir_all(&plain).unwrap();
        fs::write(plain.join("package.json"), r#"{"bin":"dist/index.js"}"#).unwrap();
        assert_eq!(npm_executables("ctx7", &plain), ["ctx7"]);
    }

    #[test]
    fn npm_exact_pin_accepts_only_exact_versions() {
        fn pin(spec: &str) -> Option<&str> {
            npm_exact_pin(spec, npm_package_name(spec).unwrap())
        }
        assert_eq!(pin("ctx7@1.2.3"), Some("1.2.3"));
        assert_eq!(pin("@scope/cli@=v2.0.0-rc.1+build.5"), Some("2.0.0-rc.1"));
        for unpinned in [
            "ctx7",
            "ctx7@latest",
            "ctx7@^1.2.3",
            "ctx7@1.2",
            "ctx7@1.x",
            "ctx7@>=1.0.0",
        ] {
            assert_eq!(pin(unpinned), None, "{unpinned}");
        }
    }

    #[test]
    fn npm_installed_version_reads_package_json() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(npm_installed_version(dir.path()), None);
        fs::write(dir.path().join("package.json"), "{}").unwrap();
        assert_eq!(npm_installed_version(dir.path()), None);
        fs::write(
            dir.path().join("package.json"),
            r#"{"version":"1.0.0+abc"}"#,
        )
        .unwrap();
        assert_eq!(npm_installed_version(dir.path()).as_deref(), Some("1.0.0"));
    }

    #[cfg(unix)]
    #[test]
    fn npm_foreign_owner_detects_non_npm_executables() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("lib/node_modules");
        let cellar = dir.path().join("Cellar/ctx7/1.0/bin");
        let bin = dir.path().join("bin");
        fs::create_dir_all(root.join("ctx7")).unwrap();
        fs::create_dir_all(&cellar).unwrap();
        fs::create_dir_all(&bin).unwrap();
        fs::write(root.join("ctx7/cli.js"), "").unwrap();
        fs::write(cellar.join("ctx7"), "").unwrap();
        fs::write(bin.join("other"), "").unwrap();
        std::os::unix::fs::symlink(root.join("ctx7/cli.js"), bin.join("ctx7")).unwrap();
        std::os::unix::fs::symlink(cellar.join("ctx7"), bin.join("brewed")).unwrap();
        let root = fs::canonicalize(&root).unwrap();
        assert_eq!(npm_foreign_owner(&bin.join("ctx7"), &root), None);
        assert_eq!(
            npm_foreign_owner(&bin.join("brewed"), &root).as_deref(),
            Some("Homebrew")
        );
        assert!(npm_foreign_owner(&bin.join("other"), &root).is_some());
    }
}
