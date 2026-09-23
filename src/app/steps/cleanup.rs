use crate::app::App;
use crate::config::home_dir;
use crate::runner::have;
use std::ffi::OsString;
use std::fs;
use std::path::Path;

/// True only when `target`, once canonicalized, is strictly inside the
/// canonicalized `home` directory: never equal to it, never outside it, and
/// never `/`. Defense in depth for destructive cleanup commands — `home`
/// itself is already validated by [`home_dir`], but every individual
/// deletion target is re-verified before it can be handed to `rm -rf`.
fn is_strictly_within_home(home: &Path, target: &Path) -> bool {
    let Ok(canonical_home) = home.canonicalize() else {
        return false;
    };
    if canonical_home == Path::new("/") || canonical_home.as_os_str().is_empty() {
        return false;
    }
    let Ok(canonical_target) = target.canonicalize() else {
        return false;
    };
    canonical_target != canonical_home && canonical_target.starts_with(&canonical_home)
}

impl App {
    pub(crate) fn cleanup(&mut self) {
        let commands: &[(&str, &[&str])] = &[
            ("npm", &["cache", "clean", "--force"]),
            ("pnpm", &["store", "prune"]),
            ("yarn", &["cache", "clean"]),
            ("poetry", &["cache", "clear", "--all"]),
            ("gem", &["cleanup"]),
            ("dotnet", &["nuget", "locals", "all", "--clear"]),
            ("docker", &["system", "prune", "-f"]),
        ];
        for (cmd, args) in commands {
            self.simple_if(
                cmd,
                &format!("{cmd} {}", args.join(" ")),
                cmd,
                args,
                "not installed",
                false,
            );
        }
        if have("pip") {
            self.runner
                .command("pip cache purge", "pip", ["cache", "purge"]);
        } else if have("pip3") {
            self.runner
                .command("pip3 cache purge", "pip3", ["cache", "purge"]);
        }
        let home = match home_dir() {
            Ok(h) => h,
            Err(e) => {
                self.runner.skip("developer cache cleanup", e);
                return;
            }
        };
        let dirs = [
            "Library/Caches/deno",
            ".bun/install/cache",
            "Library/Caches/ms-playwright",
            ".m2/repository",
            ".gradle/caches",
            ".cargo/registry/cache",
            "Library/Caches/go-build",
            ".cocoapods/repos",
            "Library/Developer/Xcode/DerivedData",
            "Library/Caches/org.swift.swiftpm",
            "Library/Caches/JetBrains",
            ".bazel",
            ".cache/pants",
        ];
        for rel in dirs {
            let path = home.join(rel);
            if !path.is_dir() {
                continue;
            }
            let label = format!("rm -rf ~/{}", rel);
            if is_strictly_within_home(&home, &path) {
                self.runner
                    .command(label, "rm", [OsString::from("-rf"), path.into_os_string()]);
            } else {
                self.runner.skip(
                    label,
                    "refusing: target is not a verified descendant of $HOME",
                );
            }
        }
        let google_caches = home.join("Library/Caches/Google");
        if let Ok(entries) = fs::read_dir(&google_caches) {
            for path in entries.flatten().map(|e| e.path()).filter(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("AndroidStudio"))
            }) {
                let label = format!(
                    "rm -rf ~/{path}",
                    path = path.strip_prefix(&home).unwrap_or(&path).display()
                );
                if is_strictly_within_home(&home, &path) {
                    self.runner.command(
                        label,
                        "rm",
                        [OsString::from("-rf"), path.into_os_string()],
                    );
                } else {
                    self.runner.skip(
                        label,
                        "refusing: target is not a verified descendant of $HOME",
                    );
                }
            }
        }
        let library_caches = home.join("Library/Caches");
        if let Ok(entries) = fs::read_dir(&library_caches) {
            for path in entries.flatten().map(|e| e.path()) {
                let label = format!(
                    "rm -rf ~/Library/Caches/{}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                );
                if is_strictly_within_home(&home, &path) {
                    self.runner.command(
                        label,
                        "rm",
                        [OsString::from("-rf"), path.into_os_string()],
                    );
                } else {
                    self.runner.skip(
                        label,
                        "refusing: target is not a verified descendant of $HOME",
                    );
                }
            }
        }
    }
}
