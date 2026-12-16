use std::ffi::{OsStr, OsString};
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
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
    /// Remote installers that ran without a `pin_sha256` entry, in order.
    unpinned_installers: Vec<String>,
    color: bool,
    truecolor: bool,
    step: usize,
}

/// A 24-bit color, used for brand-colored step headers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Runner {
    pub fn new(dry_run: bool) -> Self {
        Self {
            dry_run,
            failed: false,
            results: Vec::new(),
            last_status: 0,
            brew_summary: Vec::new(),
            hidden_summary_indexes: Vec::new(),
            unpinned_installers: Vec::new(),
            color: io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none(),
            truecolor: is_truecolor(std::env::var_os("COLORTERM").as_deref()),
            step: 0,
        }
    }
    /// Prints the numbered header for the next step, bold in `color` (the
    /// step's brand color) or in the default cyan when it has none.
    pub fn step(&mut self, title: &str, color: Option<Rgb>) {
        self.step += 1;
        println!("\n────────────────────────────────────────────────────────────────────────");
        println!("{}", self.header_line(title, color));
        println!("────────────────────────────────────────────────────────────────────────");
    }
    fn header_line(&self, title: &str, color: Option<Rgb>) -> String {
        self.style(
            &header_code(color, self.truecolor),
            &format!("▶ [{}] {title}", self.step),
        )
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
    /// Records in-process work a dry run only describes (`detail` says what
    /// would happen) as a dry-run result.
    pub fn dry_run_result(&mut self, label: impl Into<String>, detail: impl Into<String>) {
        let (label, detail) = (label.into(), detail.into());
        println!("{} {label} — {detail}", self.style("33", "[dry-run]"));
        self.results.push(RunResult {
            kind: ResultKind::DryRun,
            label,
            detail,
        });
    }
    /// Prints a non-fatal warning; it is not recorded in the summary.
    pub fn warn(&self, message: impl AsRef<str>) {
        println!("{} warning: {}", self.style("33", "⚠"), message.as_ref());
    }
    /// Records that the remote installer `name` ran without a SHA-256 pin,
    /// so the summary can point at `manul pins`. Not a failure.
    pub fn note_unpinned_installer(&mut self, name: impl Into<String>) {
        let name = name.into();
        if !self.unpinned_installers.contains(&name) {
            self.unpinned_installers.push(name);
        }
    }
    /// The summary note listing unpinned installers that ran, if any.
    pub(crate) fn unpinned_note(&self) -> Option<String> {
        (!self.unpinned_installers.is_empty()).then(|| {
            format!(
                "Unpinned installers ran: {} (run `manul pins` to pin them in pin_sha256)",
                self.unpinned_installers.join(", ")
            )
        })
    }
    /// Drops the most recent result (a failed attempt about to be retried in
    /// finer steps) and restores `failed` to what it was before that attempt.
    pub fn retract_last_result(&mut self, failed_before: bool) {
        let index = self.results.len().saturating_sub(1);
        self.hidden_summary_indexes.retain(|&i| i != index);
        self.brew_summary
            .retain(|entry| entry.result_index != index);
        self.results.pop();
        self.failed = failed_before;
    }
    /// Renames the most recent result in the summary (the live line already
    /// printed keeps its original label).
    pub fn relabel_last_result(&mut self, label: impl Into<String>) {
        if let Some(last) = self.results.last_mut() {
            last.label = label.into();
        }
    }
    /// Keeps the most recent result out of the summary list; it still counts
    /// in the totals.
    pub fn hide_last_result_from_summary(&mut self) {
        if let Some(index) = self.results.len().checked_sub(1)
            && !self.hidden_summary_indexes.contains(&index)
        {
            self.hidden_summary_indexes.push(index);
        }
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
        self.execute(label, None, program, args, &[], None, true)
    }
    /// Like [`Runner::command_env`], but feeds `input` to the child's stdin
    /// instead of inheriting it, so the exact bytes in memory are what the
    /// child reads (e.g. a verified installer script for `bash -s`). The
    /// child may exit before consuming all of `input`; that is not an error.
    pub fn command_stdin<I, S>(
        &mut self,
        label: impl Into<String>,
        program: impl AsRef<OsStr>,
        args: I,
        envs: &[(OsString, OsString)],
        input: &[u8],
    ) -> bool
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.execute(label, None, program, args, envs, Some(input), false)
            .is_some()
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
        self.execute(label, dir, program, args, envs, None, false)
            .is_some()
    }
    /// Runs (or, in dry-run, prints) one command and records its result.
    /// Returns `Some` on success (or dry-run when not capturing) carrying the
    /// captured stdout+stderr when `capture` is set, else an empty string.
    /// `input`, when given, is written to the child's stdin (not captured).
    #[allow(clippy::too_many_arguments)]
    fn execute<I, S>(
        &mut self,
        label: impl Into<String>,
        dir: Option<&Path>,
        program: impl AsRef<OsStr>,
        args: I,
        envs: &[(OsString, OsString)],
        input: Option<&[u8]>,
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
        } else if let Some(input) = input {
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::inherit())
                .stderr(Stdio::inherit());
            (run_with_stdin(&mut command, input), String::new())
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
                        // Pinned packages are skipped by design, whatever the
                        // status of the upgrade they were reported with.
                        let shown_kind = if category == BrewSummaryKind::Pinned {
                            ResultKind::Skipped
                        } else {
                            self.results[entry.result_index].kind
                        };
                        entry.kind == category && shown_kind == result_kind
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
        if let Some(note) = self.unpinned_note() {
            println!("  {} {note}", self.style("33", "⚠"));
        }
        let count = |k| self.results.iter().filter(|r| r.kind == k).count();
        let dry_run = match count(ResultKind::DryRun) {
            0 => String::new(),
            n => format!(" · {n} dry-run"),
        };
        println!(
            "────────────────────────────────────────────────────────────────────────\n  {} ok · {} failed · {} skipped{dry_run}\n────────────────────────────────────────────────────────────────────────",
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

/// `COLORTERM=truecolor` (or `24bit`) advertises 24-bit color support.
/// Spawns `command` (whose stdin must be piped), writes `input` to it from a
/// separate thread so a child that streams its output cannot deadlock
/// against a full pipe, closes stdin, and waits for the exit status. A
/// broken pipe (the child exited without reading everything) is ignored.
fn run_with_stdin(command: &mut Command, input: &[u8]) -> io::Result<std::process::ExitStatus> {
    use std::io::Write;
    let mut child = command.spawn()?;
    let mut stdin = child.stdin.take().expect("stdin is piped");
    std::thread::scope(|scope| {
        let writer = scope.spawn(move || match stdin.write_all(input) {
            Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(e),
            _ => Ok(()),
        });
        let status = child.wait();
        let written = writer.join().unwrap_or(Ok(()));
        let status = status?;
        written.map(|()| status)
    })
}
fn is_truecolor(colorterm: Option<&OsStr>) -> bool {
    colorterm
        .and_then(OsStr::to_str)
        .is_some_and(|v| v.eq_ignore_ascii_case("truecolor") || v.eq_ignore_ascii_case("24bit"))
}

/// The SGR parameters for a step header: exact RGB on truecolor terminals,
/// otherwise the nearest 256-color palette entry; bold cyan without a color.
fn header_code(color: Option<Rgb>, truecolor: bool) -> String {
    match color {
        None => "1;36".to_owned(),
        Some(Rgb(r, g, b)) if truecolor => format!("1;38;2;{r};{g};{b}"),
        Some(rgb) => format!("1;38;5;{}", ansi256(rgb)),
    }
}

/// The xterm 256-color palette entry closest to `rgb`: the nearest point of
/// the 6×6×6 color cube or of the 24-step grayscale ramp, whichever is
/// closer by squared RGB distance.
fn ansi256(Rgb(r, g, b): Rgb) -> u8 {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let cube = |v: u8| -> u8 {
        match v {
            0..48 => 0,
            48..115 => 1,
            _ => (v - 35) / 40,
        }
    };
    let dist = |(x, y, z): (u8, u8, u8)| -> u32 {
        [(r, x), (g, y), (b, z)]
            .iter()
            .map(|&(a, c)| (i32::from(a) - i32::from(c)).pow(2) as u32)
            .sum()
    };
    let (cr, cg, cb) = (cube(r), cube(g), cube(b));
    let cube_rgb = (
        LEVELS[usize::from(cr)],
        LEVELS[usize::from(cg)],
        LEVELS[usize::from(cb)],
    );
    let avg = (u32::from(r) + u32::from(g) + u32::from(b)) / 3;
    let gray = if avg > 238 {
        23
    } else {
        avg.saturating_sub(3) / 10
    } as u8;
    let gray_value = 8 + 10 * gray;
    if dist((gray_value, gray_value, gray_value)) < dist(cube_rgb) {
        232 + gray
    } else {
        16 + 36 * cr + 6 * cg + cb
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

/// Whether an executable named `program` is on `PATH`; the same check as
/// [`find_in_path`], so a tool `have` accepts can also be spawned.
pub fn have(program: &str) -> bool {
    find_in_path(program).is_some()
}

/// Returns the first `PATH` entry containing an executable named `program`.
pub(crate) fn find_in_path(program: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(program))
        .find(|path| is_executable_file(path))
}

/// Whether `path` is a regular file (following symlinks) with an execute bit.
#[cfg(unix)]
fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable_file(path: &Path) -> bool {
    path.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn executable_check_requires_an_exec_bit() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tool");
        std::fs::write(&path, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(!is_executable_file(&path));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(is_executable_file(&path));
        assert!(!is_executable_file(dir.path()));
    }

    #[test]
    fn ansi256_picks_the_nearest_cube_or_gray_entry() {
        assert_eq!(ansi256(Rgb(0xFF, 0x00, 0x00)), 196);
        assert_eq!(ansi256(Rgb(0x80, 0x80, 0x80)), 244);
        assert_eq!(ansi256(Rgb(0xCB, 0x38, 0x37)), 167);
        assert_eq!(ansi256(Rgb(0x00, 0x00, 0x00)), 16);
        assert_eq!(ansi256(Rgb(0xFF, 0xFF, 0xFF)), 231);
    }

    #[test]
    fn truecolor_is_detected_from_colorterm() {
        assert!(is_truecolor(Some(OsStr::new("truecolor"))));
        assert!(is_truecolor(Some(OsStr::new("24bit"))));
        assert!(is_truecolor(Some(OsStr::new("TrueColor"))));
        assert!(!is_truecolor(Some(OsStr::new("yes"))));
        assert!(!is_truecolor(Some(OsStr::new(""))));
        assert!(!is_truecolor(None));
    }

    #[test]
    fn step_header_uses_brand_color_fallback_or_plain_text() {
        let mut runner = Runner::new(true);
        runner.step = 3;
        let npm = Some(Rgb(0xCB, 0x38, 0x37));
        runner.color = false;
        runner.truecolor = true;
        assert_eq!(runner.header_line("npm tools", npm), "▶ [3] npm tools");
        runner.color = true;
        assert_eq!(
            runner.header_line("npm tools", npm),
            "\x1b[1;38;2;203;56;55m▶ [3] npm tools\x1b[0m"
        );
        runner.truecolor = false;
        assert_eq!(
            runner.header_line("npm tools", npm),
            "\x1b[1;38;5;167m▶ [3] npm tools\x1b[0m"
        );
        assert_eq!(
            runner.header_line("mo: clean", None),
            "\x1b[1;36m▶ [3] mo: clean\x1b[0m"
        );
    }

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
    fn retracting_a_failed_attempt_restores_the_earlier_state() {
        let mut runner = Runner::new(false);
        runner.ok("first", "done");
        runner.fail("batch", "exit 1");
        runner.retract_last_result(false);
        assert!(!runner.failed);
        assert_eq!(runner.results.len(), 1);
        assert_eq!(runner.results[0].label, "first");

        runner.fail("earlier", "exit 1");
        runner.fail("batch", "exit 1");
        runner.retract_last_result(true);
        assert!(
            runner.failed,
            "an earlier failure must survive the retraction"
        );
        assert_eq!(runner.results.len(), 2);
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
    fn command_stdin_feeds_input_and_records_the_exit_status() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("stdin.out");
        let mut runner = Runner::new(false);
        // Shell builtins only: other tests swap `$PATH` concurrently.
        let script = format!(
            "IFS= read -r line; printf %s \"$line\" > '{}'",
            out.display()
        );
        assert!(runner.command_stdin("ok", "/bin/sh", ["-c", &script], &[], b"payload"));
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "payload");
        assert!(!runner.command_stdin("bad", "/bin/sh", ["-c", "exit 3"], &[], b"x"));
        assert!(runner.failed);
        assert_eq!(runner.last_status, 3);
    }

    #[test]
    fn unpinned_installers_are_listed_once_without_failing() {
        let mut runner = Runner::new(false);
        assert_eq!(runner.unpinned_note(), None);
        runner.note_unpinned_installer("Homebrew");
        runner.note_unpinned_installer("rustup");
        runner.note_unpinned_installer("Homebrew");
        assert!(!runner.failed);
        assert!(runner.results.is_empty());
        assert_eq!(
            runner.unpinned_note().as_deref(),
            Some(
                "Unpinned installers ran: Homebrew, rustup (run `manul pins` to pin them in pin_sha256)"
            )
        );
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
