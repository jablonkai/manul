use std::ffi::{OsStr, OsString};
use std::io::{self, IsTerminal};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResultKind {
    Ok,
    Failed,
    Skipped,
    DryRun,
}
#[derive(Debug)]
pub struct RunResult {
    pub kind: ResultKind,
    pub label: String,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BrewSummaryKind {
    Installed,
    AlreadyInstalled,
    Upgraded,
    /// Outdated but pinned, so `brew upgrade` leaves it alone.
    Pinned,
    Update,
}

#[derive(Debug)]
struct BrewSummaryEntry {
    result_index: usize,
    kind: BrewSummaryKind,
    items: Vec<String>,
}

pub struct Runner {
    pub dry_run: bool,
    pub failed: bool,
    pub results: Vec<RunResult>,
    pub last_status: i32,
    brew_summary: Vec<BrewSummaryEntry>,
    hidden_summary_indexes: Vec<usize>,
    color: bool,
    step: usize,
}

impl Runner {
    pub fn new(dry_run: bool) -> Self {
        Self {
            dry_run,
            failed: false,
            results: Vec::new(),
            last_status: 0,
            brew_summary: Vec::new(),
            hidden_summary_indexes: Vec::new(),
            color: io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none(),
            step: 0,
        }
    }
    pub fn step(&mut self, title: &str) {
        self.step += 1;
        println!("\n────────────────────────────────────────────────────────────────────────");
        println!(
            "{}",
            self.style("1;36", &format!("▶ [{}] {title}", self.step))
        );
        println!("────────────────────────────────────────────────────────────────────────");
    }
    pub fn skip(&mut self, label: impl Into<String>, reason: impl Into<String>) {
        let (label, reason) = (label.into(), reason.into());
        println!("{} {label} — {reason}", self.style("33", "⊘"));
        self.results.push(RunResult {
            kind: ResultKind::Skipped,
            label,
            detail: reason,
        });
    }
    /// Records a genuine error (malformed input, unknown/invalid selection,
    /// filesystem or validation failure) as a failed `RunResult`, sets
    /// `failed`, and prints it — the single path every such error should go
    /// through so the summary tally and exit code always agree. `Skipped`
    /// stays reserved for intentionally-unavailable-or-inapplicable work.
    pub fn fail(&mut self, label: impl Into<String>, detail: impl Into<String>) {
        let (label, detail) = (label.into(), detail.into());
        println!("{} {label} — {detail}", self.style("31", "✗"));
        self.failed = true;
        self.results.push(RunResult {
            kind: ResultKind::Failed,
            label,
            detail,
        });
    }
    /// Records work done in-process (no command to run) as succeeded.
    pub fn ok(&mut self, label: impl Into<String>, detail: impl Into<String>) {
        let (label, detail) = (label.into(), detail.into());
        println!("{} {label} — {detail}", self.style("32", "✓"));
        self.results.push(RunResult {
            kind: ResultKind::Ok,
            label,
            detail,
        });
    }
    /// Prints a non-fatal warning; it is not recorded in the summary.
    pub fn warn(&self, message: impl AsRef<str>) {
        println!("{} warning: {}", self.style("33", "⚠"), message.as_ref());
    }
    pub fn skip_without_summary(&mut self, label: impl Into<String>, reason: impl Into<String>) {
        self.skip(label, reason);
        self.hidden_summary_indexes.push(self.results.len() - 1);
    }
    pub fn command<I, S>(
        &mut self,
        label: impl Into<String>,
        program: impl AsRef<OsStr>,
        args: I,
    ) -> bool
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.command_in(label, None, program, args, &[])
    }
    pub fn command_env<I, S>(
        &mut self,
        label: impl Into<String>,
        program: impl AsRef<OsStr>,
        args: I,
        envs: &[(OsString, OsString)],
    ) -> bool
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.command_in(label, None, program, args, envs)
    }
    pub fn command_at<I, S>(
        &mut self,
        label: impl Into<String>,
        dir: &Path,
        program: impl AsRef<OsStr>,
        args: I,
    ) -> bool
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.command_in(label, Some(dir), program, args, &[])
    }
    /// Like [`Runner::command`], but captures stdout and stderr instead of
    /// streaming them. Returns the combined output on success; `None` in
    /// dry-run (the command is only printed) or on failure, where the captured
    /// output is printed for diagnosis and the failure is recorded as usual.
    pub fn command_capture<I, S>(
        &mut self,
        label: impl Into<String>,
        program: impl AsRef<OsStr>,
        args: I,
    ) -> Option<String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.execute(label, None, program, args, &[], true)
    }
    fn command_in<I, S>(
        &mut self,
        label: impl Into<String>,
        dir: Option<&Path>,
        program: impl AsRef<OsStr>,
        args: I,
        envs: &[(OsString, OsString)],
    ) -> bool
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.execute(label, dir, program, args, envs, false)
            .is_some()
    }
    /// Runs (or, in dry-run, prints) one command and records its result.
    /// Returns `Some` on success (or dry-run when not capturing) carrying the
    /// captured stdout+stderr when `capture` is set, else an empty string.
    fn execute<I, S>(
        &mut self,
        label: impl Into<String>,
        dir: Option<&Path>,
        program: impl AsRef<OsStr>,
        args: I,
        envs: &[(OsString, OsString)],
        capture: bool,
    ) -> Option<String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let label = label.into();
        let args: Vec<OsString> = args.into_iter().map(|x| x.as_ref().to_owned()).collect();
        let display = std::iter::once(program.as_ref().to_string_lossy().into_owned())
            .chain(args.iter().map(|x| x.to_string_lossy().into_owned()))
            .collect::<Vec<_>>()
            .join(" ");
        if self.dry_run {
            println!("{} $ {display}", self.style("33", "[dry-run]"));
            self.results.push(RunResult {
                kind: ResultKind::DryRun,
                label,
                detail: "dry-run".into(),
            });
            self.last_status = 0;
            return (!capture).then(String::new);
        }
        println!("{}", self.style("2", &format!("$ {display}")));
        let start = Instant::now();
        let mut command = Command::new(program);
        command.args(&args);
        if let Some(dir) = dir {
            command.current_dir(dir);
        }
        for (k, v) in envs {
            command.env(k, v);
        }
        let (status, captured) = if capture {
            match command.stdin(Stdio::null()).output() {
                Ok(output) => {
                    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
                    text.push_str(&String::from_utf8_lossy(&output.stderr));
                    (Ok(output.status), text)
                }
                Err(e) => (Err(e), String::new()),
            }
        } else {
            let status = command
                .stdin(Stdio::inherit())
                .stdout(Stdio::inherit())
                .stderr(Stdio::inherit())
                .status();
            (status, String::new())
        };
        let (ok, code) = match status {
            Ok(s) => (s.success(), s.code().unwrap_or(1)),
            Err(e) => {
                eprintln!("{e}");
                (false, 1)
            }
        };
        if !ok && !captured.trim().is_empty() {
            println!("{}", captured.trim_end());
        }
        self.last_status = code;
        let kind = if ok {
            ResultKind::Ok
        } else {
            self.failed = true;
            ResultKind::Failed
        };
        let mark = self.style(if ok { "32" } else { "31" }, if ok { "✓" } else { "✗" });
        println!("{mark} {label} ({}s)", start.elapsed().as_secs());
        self.results.push(RunResult {
            kind,
            label,
            detail: format!("{}s", start.elapsed().as_secs()),
        });
        ok.then_some(captured)
    }
    pub fn group_last_brew_result<I, S>(&mut self, kind: BrewSummaryKind, items: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        if !self.results.is_empty() {
            self.brew_summary.push(BrewSummaryEntry {
                result_index: self.results.len() - 1,
                kind,
                items: items.into_iter().map(Into::into).collect(),
            });
        }
    }
    pub fn summary(&self) {
        println!(
            "\n────────────────────────────────────────────────────────────────────────\nSummary\n────────────────────────────────────────────────────────────────────────"
        );
        if self.results.is_empty() {
            println!("  (no steps ran — check --only/--skip)");
        }
        let grouped_indexes: Vec<usize> = self
            .brew_summary
            .iter()
            .map(|entry| entry.result_index)
            .collect();
        for category in [
            BrewSummaryKind::Installed,
            BrewSummaryKind::Upgraded,
            BrewSummaryKind::Pinned,
            BrewSummaryKind::Update,
        ] {
            for result_kind in [
                ResultKind::Ok,
                ResultKind::Failed,
                ResultKind::Skipped,
                ResultKind::DryRun,
            ] {
                let items: Vec<&str> = self
                    .brew_summary
                    .iter()
                    .filter(|entry| {
                        entry.kind == category
                            && self.results[entry.result_index].kind == result_kind
                    })
                    .flat_map(|entry| entry.items.iter().map(String::as_str))
                    .collect();
                if items.is_empty() {
                    continue;
                }
                let (mark, color) = result_style(result_kind);
                let label = match (category, result_kind) {
                    (BrewSummaryKind::Installed, ResultKind::Failed) => "Brew installation failed",
                    (BrewSummaryKind::Installed, ResultKind::DryRun) => "Brew would install",
                    (BrewSummaryKind::Installed, _) => "Brew installed",
                    (BrewSummaryKind::AlreadyInstalled, _) => "Brew already installed",
                    (BrewSummaryKind::Upgraded, ResultKind::Failed) => "Brew upgrade failed",
                    (BrewSummaryKind::Upgraded, ResultKind::DryRun) => "Brew would upgrade",
                    (BrewSummaryKind::Upgraded, _) => "Brew upgraded",
                    (BrewSummaryKind::Pinned, _) => "Brew pinned (not upgraded)",
                    (BrewSummaryKind::Update, ResultKind::Failed) => "Brew update failed",
                    (BrewSummaryKind::Update, ResultKind::DryRun) => "Brew would update",
                    (BrewSummaryKind::Update, _) => "Brew update",
                };
                println!(
                    "  {} {label}: {}",
                    self.style(color, mark),
                    items.join(", ")
                );
            }
        }
        for (index, r) in self.results.iter().enumerate() {
            if grouped_indexes.contains(&index) || self.hidden_summary_indexes.contains(&index) {
                continue;
            }
            let (mark, color) = result_style(r.kind);
            println!("  {} {} ({})", self.style(color, mark), r.label, r.detail);
        }
        let count = |k| self.results.iter().filter(|r| r.kind == k).count();
        println!(
            "────────────────────────────────────────────────────────────────────────\n  {} ok · {} failed · {} skipped\n────────────────────────────────────────────────────────────────────────",
            count(ResultKind::Ok),
            count(ResultKind::Failed),
            count(ResultKind::Skipped)
        );
    }
    pub fn colors(&self) -> bool {
        self.color
    }
    fn style(&self, code: &str, text: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }
}

fn result_style(kind: ResultKind) -> (&'static str, &'static str) {
    match kind {
        ResultKind::Ok => ("✓", "32"),
        ResultKind::Failed => ("✗", "31"),
        ResultKind::Skipped => ("⊘", "33"),
        ResultKind::DryRun => ("➜", "33"),
    }
}

/// Runs a read-only listing such as `uv tool list` (also during dry-run,
/// with stdin closed) and returns its stdout, or `exited with <status>` when
/// it fails.
pub fn query(program: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!("exited with {}", output.status));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn have(program: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| dir.join(program).is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fail_sets_the_flag_and_records_exactly_one_failed_result() {
        let mut runner = Runner::new(false);
        runner.fail("skills", "unknown skill group: bogus");
        assert!(runner.failed);
        assert_eq!(runner.results.len(), 1);
        assert_eq!(runner.results[0].kind, ResultKind::Failed);
        assert_eq!(runner.results[0].label, "skills");
        assert_eq!(runner.results[0].detail, "unknown skill group: bogus");
    }

    #[test]
    fn command_capture_only_prints_in_dry_run() {
        let mut runner = Runner::new(true);
        assert_eq!(runner.command_capture("x", "false", ["-l"]), None);
        assert!(!runner.failed);
        assert_eq!(runner.results[0].kind, ResultKind::DryRun);
    }

    #[cfg(unix)]
    #[test]
    fn command_capture_returns_output_or_records_failure() {
        let mut runner = Runner::new(false);
        let out = runner.command_capture("ok", "/bin/sh", ["-c", "echo out; echo err >&2"]);
        assert_eq!(out.as_deref(), Some("out\nerr\n"));
        assert!(!runner.failed);
        assert_eq!(
            runner.command_capture("bad", "/bin/sh", ["-c", "exit 3"]),
            None
        );
        assert!(runner.failed);
        assert_eq!(runner.last_status, 3);
        assert_eq!(runner.results[1].kind, ResultKind::Failed);
    }

    #[test]
    fn skip_never_sets_the_failed_flag() {
        let mut runner = Runner::new(false);
        runner.skip("brew install", "Homebrew not installed");
        assert!(!runner.failed);
        assert_eq!(runner.results.len(), 1);
        assert_eq!(runner.results[0].kind, ResultKind::Skipped);
    }
}
