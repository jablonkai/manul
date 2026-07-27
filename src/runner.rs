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
            return true;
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
        let status = command
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .status();
        let (ok, code) = match status {
            Ok(s) => (s.success(), s.code().unwrap_or(1)),
            Err(e) => {
                eprintln!("{e}");
                (false, 1)
            }
        };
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
        ok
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

pub fn have(program: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| dir.join(program).is_file())
}
