use crate::app::App;
use crate::runner::have;

/// One update listed by `softwareupdate -l`.
#[derive(Debug, PartialEq)]
struct PendingUpdate {
    label: String,
    title: Option<String>,
    restart: bool,
}

/// Parses `softwareupdate -l` output (stdout and stderr combined). Each
/// update starts with a `* Label: <label>` line (older releases print
/// `* <label>`), followed by indented detail lines such as
/// `Title: macOS Sonoma 14.5, Version: 14.5, …, Action: restart,` or, in the
/// legacy format, `macOS 10.13.6 Update (10.13.6), 1234K [recommended] [restart]`.
/// Anything else, including `No new software available.`, is ignored.
fn parse_softwareupdate_list(text: &str) -> Vec<PendingUpdate> {
    let mut updates: Vec<PendingUpdate> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("* ") {
            let label = rest.strip_prefix("Label:").unwrap_or(rest).trim();
            if !label.is_empty() {
                updates.push(PendingUpdate {
                    label: label.to_owned(),
                    title: None,
                    restart: false,
                });
            }
            continue;
        }
        let Some(update) = updates.last_mut() else {
            continue;
        };
        if trimmed.is_empty() || !line.starts_with(char::is_whitespace) {
            continue;
        }
        if trimmed.contains("Action: restart") || trimmed.contains("[restart]") {
            update.restart = true;
        }
        if update.title.is_none() {
            let title = match trimmed.strip_prefix("Title:") {
                Some(rest) => rest.split(',').next(),
                None => trimmed.split(" (").next(),
            };
            update.title = title
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_owned);
        }
    }
    updates
}

/// The concise summary printed after the check: one headline plus one line
/// per pending update and an install hint.
fn summarize(updates: &[PendingUpdate]) -> Vec<String> {
    if updates.is_empty() {
        return vec!["macOS: no updates pending".into()];
    }
    let restart = updates.iter().filter(|u| u.restart).count();
    let mut lines = vec![format!(
        "macOS: {} update(s) pending ({restart} require restart)",
        updates.len()
    )];
    lines.extend(updates.iter().map(|u| {
        let mut line = format!("  - {}", u.label);
        if let Some(title) = u.title.as_deref().filter(|t| *t != u.label) {
            line.push_str(&format!(" — {title}"));
        }
        if u.restart {
            line.push_str(" [restart]");
        }
        line
    }));
    lines.push("Install manually with: softwareupdate -i -a".into());
    lines
}

impl App {
    /// Check-only: lists pending macOS updates with `softwareupdate -l` and
    /// prints a summary. Updates are never installed unattended, because
    /// they may require a restart.
    pub(crate) fn macos_updates(&mut self) {
        if !have("softwareupdate") {
            self.runner.skip("softwareupdate -l", "not available");
            return;
        }
        let Some(output) =
            self.runner
                .command_capture("softwareupdate -l", "softwareupdate", ["-l"])
        else {
            return;
        };
        for line in summarize(&parse_softwareupdate_list(&output)) {
            println!("{line}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update(label: &str, title: Option<&str>, restart: bool) -> PendingUpdate {
        PendingUpdate {
            label: label.into(),
            title: title.map(Into::into),
            restart,
        }
    }

    #[test]
    fn parses_no_updates() {
        let text =
            "Software Update Tool\n\nFinding available software\nNo new software available.\n";
        assert!(parse_softwareupdate_list(text).is_empty());
        assert_eq!(summarize(&[]), ["macOS: no updates pending"]);
    }

    #[test]
    fn parses_modern_listing_with_restart_actions() {
        let text = "Software Update Tool\n\nFinding available software\n\
            Software Update found the following new or updated software:\n\
            * Label: macOS Sonoma 14.5-23F79\n\
            \tTitle: macOS Sonoma 14.5, Version: 14.5, Size: 6614560KiB, Recommended: YES, Action: restart,\n\
            * Label: Safari17.5VenturaAuto-17.5\n\
            \tTitle: Safari, Version: 17.5, Size: 157440KiB, Recommended: YES, \n\
            * Label: Command Line Tools for Xcode-15.3\n\
            \tTitle: Command Line Tools for Xcode, Version: 15.3, Size: 707132K, Recommended: YES, \n";
        let updates = parse_softwareupdate_list(text);
        assert_eq!(
            updates,
            [
                update("macOS Sonoma 14.5-23F79", Some("macOS Sonoma 14.5"), true),
                update("Safari17.5VenturaAuto-17.5", Some("Safari"), false),
                update(
                    "Command Line Tools for Xcode-15.3",
                    Some("Command Line Tools for Xcode"),
                    false
                ),
            ]
        );
        let summary = summarize(&updates);
        assert_eq!(summary[0], "macOS: 3 update(s) pending (1 require restart)");
        assert_eq!(
            summary[1],
            "  - macOS Sonoma 14.5-23F79 — macOS Sonoma 14.5 [restart]"
        );
        assert_eq!(summary[2], "  - Safari17.5VenturaAuto-17.5 — Safari");
        assert_eq!(
            summary.last().unwrap(),
            "Install manually with: softwareupdate -i -a"
        );
    }

    #[test]
    fn parses_legacy_listing_with_restart_tags() {
        let text = "Software Update found the following new or updated software:\n   \
            * macOS High Sierra 10.13.6 Update-\n\
            \tmacOS High Sierra 10.13.6 Update ( ), 1234567K [recommended] [restart]\n   \
            * iTunesX-12.8\n\
            \tiTunes (12.8), 273614K [recommended]\n";
        assert_eq!(
            parse_softwareupdate_list(text),
            [
                update(
                    "macOS High Sierra 10.13.6 Update-",
                    Some("macOS High Sierra 10.13.6 Update"),
                    true
                ),
                update("iTunesX-12.8", Some("iTunes"), false),
            ]
        );
    }

    #[test]
    fn ignores_unindented_text_and_empty_labels() {
        let text = "*  \nNo new software available.\n* Label: Foo\nAction: restart\n";
        assert_eq!(
            parse_softwareupdate_list(text),
            [update("Foo", None, false)]
        );
        let summary = summarize(&parse_softwareupdate_list(text));
        assert_eq!(summary[1], "  - Foo");
    }
}
