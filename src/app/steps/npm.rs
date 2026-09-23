use crate::app::App;
use crate::app::paths::find_in_path;
use crate::config::npm_package_name;
use crate::runner::have;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

/// Runs the read-only `npm root --global` query (also during dry-run) and
/// returns the global `node_modules` directory.
fn npm_global_root() -> Result<PathBuf, String> {
    let output = Command::new("npm")
        .args(["root", "--global"])
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!("exited with {}", output.status));
    }
    let root = String::from_utf8_lossy(&output.stdout).trim().to_owned();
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

/// Classifies who owns the executable at `path`: `None` when it resolves
/// into npm's global `node_modules` (`npm_root`, canonicalized), otherwise
/// a short owner description such as `Homebrew`.
fn npm_foreign_owner(path: &Path, npm_root: &Path) -> Option<String> {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if resolved.starts_with(npm_root) {
        return None;
    }
    let brew_prefixes = env::var_os("HOMEBREW_PREFIX")
        .map(PathBuf::from)
        .into_iter()
        .chain(["/opt/homebrew", "/home/linuxbrew/.linuxbrew"].map(PathBuf::from));
    let homebrew = resolved
        .components()
        .any(|c| c.as_os_str() == "Cellar" || c.as_os_str() == "Caskroom")
        || brew_prefixes
            .into_iter()
            .any(|prefix| resolved.starts_with(prefix));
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
    /// packages are never touched (no blanket `npm update -g`). A missing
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
                (true, _) if !update => {
                    self.runner.skip(install_label, "already installed");
                }
                (installed, foreign) => {
                    if let Some((exe, path, owner)) = foreign {
                        self.runner.warn(format!(
                            "'{exe}' resolves to {} owned by {owner}, shadowing or conflicting with npm's {name}",
                            path.display()
                        ));
                    }
                    let label = if installed {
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
