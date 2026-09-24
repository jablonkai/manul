use super::*;
use std::path::{Path, PathBuf};

/// Fake `mise` that logs `<cwd>|<args>`, fails in projects containing a
/// `fail` marker, and appends to the tracked `mise.toml` when a `touch`
/// marker exists (standing in for an unexpected tracked change).
#[cfg(unix)]
const FAKE_MISE: &str = "#!/bin/sh\n\
printf '%s|%s\\n' \"$(pwd -P)\" \"$*\" >> \"$MANUL_TEST_LOG\"\n\
if [ -f touch ]; then echo '# changed' >> mise.toml; fi\n\
[ ! -f fail ]\n";

#[cfg(unix)]
struct Env {
    _dir: tempfile::TempDir,
    root: PathBuf,
    bin: PathBuf,
    config: PathBuf,
    log: PathBuf,
}

#[cfg(unix)]
impl Env {
    fn new(with_mise: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (bin, config) = (root.join("bin"), root.join("config"));
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir_all(&config).unwrap();
        fs::write(
            config.join("config.toml"),
            "steps = [{ id = \"mise-projects\", enabled = true }]\n",
        )
        .unwrap();
        if with_mise {
            make_executable(&bin.join("mise"), FAKE_MISE);
        }
        let log = root.join("mise.log");
        Self {
            _dir: dir,
            root,
            bin,
            config,
            log,
        }
    }

    /// Creates a project directory holding `files` (empty unless named
    /// `mise.toml`) without registering it.
    fn project(&self, name: &str, files: &[&str]) -> PathBuf {
        let path = self.root.join(name);
        fs::create_dir_all(&path).unwrap();
        for file in files {
            fs::write(path.join(file), "").unwrap();
        }
        path
    }

    fn register(&self, projects: &[&Path]) {
        let text: String = projects
            .iter()
            .map(|p| format!("{}\n", p.display()))
            .collect();
        fs::write(self.config.join("projects"), text).unwrap();
    }

    fn run(&self, args: &[&str]) -> (std::process::Output, String) {
        let output = manul()
            .env("HOME", &self.root)
            .env("MANUL_CONFIG_DIR", &self.config)
            .env("MANUL_TEST_LOG", &self.log)
            .env("PATH", &self.bin)
            .args(args)
            .output()
            .unwrap();
        (output, fs::read_to_string(&self.log).unwrap_or_default())
    }
}

#[cfg(unix)]
#[test]
fn mise_projects_is_skipped_when_mise_is_missing() {
    let env = Env::new(false);
    let project = env.project("app", &["mise.toml"]);
    env.register(&[&project]);
    let (output, _) = env.run(&["--only", "mise-projects"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "stdout: {stdout}");
    assert!(
        stdout.contains("mise projects — not installed"),
        "stdout: {stdout}"
    );
}

#[cfg(unix)]
#[test]
fn mise_projects_is_opt_in() {
    let env = Env::new(true);
    fs::remove_file(env.config.join("config.toml")).unwrap();
    let (output, _) = env.run(&["--list"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout
            .lines()
            .find(|line| line.starts_with("mise-projects"))
            .unwrap()
            .contains("(skipped by config)"),
        "stdout: {stdout}"
    );
}

#[cfg(unix)]
#[test]
fn mise_install_runs_per_eligible_project_and_failures_do_not_stop_others() {
    let env = Env::new(true);
    let toml = env.project("toml", &["mise.toml"]);
    let broken = env.project("broken", &[".mise.toml", "fail"]);
    let versions = env.project("versions", &[".tool-versions"]);
    let plain = env.project("plain", &[]);
    let gone = env.root.join("gone");
    env.register(&[&toml, &broken, &versions, &plain, &gone]);

    let (output, log) = env.run(&["--only", "mise-projects"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "stdout: {stdout}");
    let calls: Vec<_> = log.lines().collect();
    assert_eq!(
        calls,
        [
            format!("{}|install", toml.display()),
            format!("{}|install", broken.display()),
            format!("{}|install", versions.display()),
        ]
    );
    assert!(
        stdout.contains(&format!(
            "mise install {} — no mise.toml, .mise.toml or .tool-versions",
            plain.display()
        )),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains(&format!(
            "mise install {} — missing directory (run 'manul project prune')",
            gone.display()
        )),
        "stdout: {stdout}"
    );
    let summary = stdout.split("\nSummary\n").nth(1).unwrap();
    assert!(
        summary.contains("2 ok · 1 failed · 2 skipped"),
        "summary: {summary}"
    );
}

#[cfg(unix)]
#[test]
fn mise_dry_run_prints_commands_without_running_mise() {
    let env = Env::new(true);
    let project = env.project("app", &[".tool-versions"]);
    env.register(&[&project]);
    let (output, log) = env.run(&["--dry-run", "--only", "mise-projects"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "stdout: {stdout}");
    assert!(log.is_empty(), "mise must not run in dry-run: {log}");
    assert!(
        stdout.contains("[dry-run] $ mise install"),
        "stdout: {stdout}"
    );
}

#[cfg(unix)]
#[test]
fn mise_projects_without_registered_projects_is_skipped() {
    let env = Env::new(true);
    let (output, log) = env.run(&["--only", "mise-projects"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "stdout: {stdout}");
    assert!(log.is_empty());
    assert!(
        stdout.contains("mise projects — no registered projects"),
        "stdout: {stdout}"
    );
}

/// Finds the real `git` on the test's own PATH, if any.
#[cfg(unix)]
fn real_git() -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join("git"))
        .find(|path| path.is_file())
}

#[cfg(unix)]
fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args([
            "-c",
            "user.name=manul",
            "-c",
            "user.email=manul@example.com",
        ])
        .args(args)
        .current_dir(dir)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

#[cfg(unix)]
#[test]
fn mise_install_warns_about_unexpected_tracked_changes() {
    let Some(real_git) = real_git() else {
        eprintln!("skipping: git not found on PATH");
        return;
    };
    let env = Env::new(true);
    std::os::unix::fs::symlink(real_git, env.bin.join("git")).unwrap();
    let clean = env.project("clean", &["mise.toml"]);
    let touched = env.project("touched", &["mise.toml", "touch"]);
    for project in [&clean, &touched] {
        git(project, &["init", "-q"]);
        git(project, &["add", "mise.toml"]);
        git(project, &["commit", "-q", "-m", "init"]);
    }
    env.register(&[&clean, &touched]);

    let (output, _) = env.run(&["--only", "mise-projects"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "stdout: {stdout}");
    let warnings: Vec<_> = stdout
        .lines()
        .filter(|line| line.contains("warning: mise install changed tracked files"))
        .collect();
    assert_eq!(warnings.len(), 1, "stdout: {stdout}");
    assert!(
        warnings[0].contains(&touched.display().to_string()),
        "{stdout}"
    );
    assert!(stdout.contains(" M mise.toml"), "stdout: {stdout}");
    // Reported only: the change is left in place.
    assert!(
        fs::read_to_string(touched.join("mise.toml"))
            .unwrap()
            .contains("# changed")
    );
}
