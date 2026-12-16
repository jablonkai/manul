//! `manul brew drift`: report installed Homebrew-managed packages that are not
//! in the `[brew]` config. Read-only: nothing is installed, removed or saved.

use crate::app::steps::brew::{
    list_stdout, parse_vscode_extensions, parse_whalebrew_list, short_lower,
};
use crate::config::{
    Config, valid_brew_package, valid_brew_tap, valid_mas_id, valid_vscode_extension,
    valid_whalebrew_image,
};
use crate::runner::have;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Formula,
    Cask,
    Mas,
    Vscode,
    Tap,
    Whalebrew,
}

impl Kind {
    const ALL: [Kind; 6] = [
        Kind::Formula,
        Kind::Cask,
        Kind::Mas,
        Kind::Vscode,
        Kind::Tap,
        Kind::Whalebrew,
    ];

    fn heading(self) -> &'static str {
        match self {
            Kind::Formula => "Formulae",
            Kind::Cask => "Casks",
            Kind::Mas => "Mac App Store apps",
            Kind::Vscode => "VS Code extensions",
            Kind::Tap => "Taps",
            Kind::Whalebrew => "Whalebrew images",
        }
    }
    /// The `manul brew install TYPE` argument that adopts this kind.
    fn install_type(self) -> &'static str {
        match self {
            Kind::Formula => "brew",
            Kind::Cask => "cask",
            Kind::Mas => "mas",
            Kind::Vscode => "vscode",
            Kind::Tap => "tap",
            Kind::Whalebrew => "whalebrew",
        }
    }
}

/// One installed package missing from the config. `id` is what the adopt
/// command takes; `label` is what is shown (the app name for `mas`).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    id: String,
    label: String,
}

#[derive(Debug, PartialEq, Eq)]
enum Section {
    Drift(Kind, Vec<Entry>),
    Skipped(Kind, String),
}

/// Trimmed, non-empty lines of a package listing (`brew leaves`,
/// `brew list --cask`).
fn parse_names(stdout: &str) -> Vec<String> {
    stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// `(id, name)` pairs from `mas list`, whose lines look like
/// `497799835  Xcode  (15.0)`; the trailing version is dropped.
fn parse_mas_apps(stdout: &str) -> Vec<(String, String)> {
    stdout
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let (id, rest) = line.split_once(char::is_whitespace)?;
            if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let rest = rest.trim();
            let name = match rest.rfind(" (") {
                Some(index) if rest.ends_with(')') => rest[..index].trim_end(),
                _ => rest,
            };
            Some((id.to_owned(), name.to_owned()))
        })
        .collect()
}

/// The config entries an installed package of `kind` is matched against,
/// normalized the same way as the installed names (see `installed_key`).
/// Legacy untyped entries count as both formulae and casks, and the PACKAGE
/// of each `manul init` `CMD|PACKAGE` entry counts for its kind. The tap of a
/// tap-qualified formula or cask entry counts as a configured tap, because
/// Homebrew taps it on install.
fn configured_keys(config: &Config, kind: Kind) -> HashSet<String> {
    let homebrew = |typed: &[String], init: &[String]| {
        typed
            .iter()
            .chain(&config.legacy_brew_packages)
            .map(String::as_str)
            .chain(
                init.iter()
                    .filter_map(|entry| entry.split_once('|').map(|(_, package)| package)),
            )
            .map(short_lower)
            .collect()
    };
    match kind {
        Kind::Formula => homebrew(&config.brew_brews, &config.init_brew_formulas),
        Kind::Cask => homebrew(&config.brew_casks, &config.init_brew_casks),
        Kind::Mas => config.brew_mas.iter().cloned().collect(),
        Kind::Vscode => config
            .brew_vscode
            .iter()
            .map(|ext| {
                ext.split_once('@')
                    .map_or(ext.as_str(), |(id, _)| id)
                    .to_ascii_lowercase()
            })
            .collect(),
        Kind::Tap => {
            let init = config
                .init_brew_formulas
                .iter()
                .chain(&config.init_brew_casks)
                .filter_map(|entry| entry.split_once('|').map(|(_, package)| package));
            config
                .brew_brews
                .iter()
                .chain(&config.brew_casks)
                .chain(&config.legacy_brew_packages)
                .map(String::as_str)
                .chain(init)
                .filter_map(|package| package.rsplit_once('/').map(|(tap, _)| tap))
                .chain(config.brew_taps.iter().map(String::as_str))
                .map(str::to_ascii_lowercase)
                .collect()
        }
        Kind::Whalebrew => config.brew_whalebrew.iter().cloned().collect(),
    }
}

fn installed_key(kind: Kind, id: &str) -> String {
    match kind {
        Kind::Formula | Kind::Cask => short_lower(id),
        Kind::Mas | Kind::Whalebrew => id.to_owned(),
        Kind::Vscode | Kind::Tap => id.to_ascii_lowercase(),
    }
}

/// Installed entries whose key is not configured, sorted by label.
fn unconfigured(kind: Kind, installed: Vec<Entry>, configured: &HashSet<String>) -> Vec<Entry> {
    let mut drift: Vec<Entry> = installed
        .into_iter()
        .filter(|entry| !configured.contains(&installed_key(kind, &entry.id)))
        .collect();
    drift.sort_by_key(|entry| entry.label.to_ascii_lowercase());
    drift.dedup();
    drift
}

/// Every name Homebrew knows each package in `brew info --json=v2` output
/// by — name, full name, aliases and old names (formulae); token, full token
/// and old tokens (casks) — keyed by its short installed name.
fn info_names(json: &str) -> Option<Vec<(String, Vec<String>)>> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let strings = |entry: &serde_json::Value, keys: &[&str]| -> Vec<String> {
        keys.iter()
            .flat_map(|key| match entry.get(*key) {
                Some(serde_json::Value::String(s)) => vec![s.clone()],
                Some(serde_json::Value::Array(items)) => items
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_owned)
                    .collect(),
                _ => Vec::new(),
            })
            .map(|name| short_lower(&name))
            .collect()
    };
    let mut out = Vec::new();
    for (list, primary, keys) in [
        (
            "formulae",
            "name",
            &["name", "full_name", "aliases", "oldnames", "oldname"][..],
        ),
        ("casks", "token", &["token", "full_token", "old_tokens"][..]),
    ] {
        for entry in value.get(list)?.as_array()? {
            let Some(name) = entry.get(primary).and_then(serde_json::Value::as_str) else {
                continue;
            };
            out.push((short_lower(name), strings(entry, keys)));
        }
    }
    Some(out)
}

/// Drops candidates Homebrew also knows under a configured name (an alias
/// such as `python3`, or a renamed formula/cask).
fn drop_aliased(
    candidates: Vec<Entry>,
    names: &[(String, Vec<String>)],
    configured: &HashSet<String>,
) -> Vec<Entry> {
    candidates
        .into_iter()
        .filter(|entry| {
            let key = short_lower(&entry.id);
            !names
                .iter()
                .any(|(name, all)| *name == key && all.iter().any(|n| configured.contains(n)))
        })
        .collect()
}

/// Adds the alias-resolved check for formula/cask candidates with one
/// `brew info` call over the (installed, so always resolvable) candidates.
/// Returns the remaining candidates and an optional note on failure.
fn resolve_aliases(
    kind: Kind,
    candidates: Vec<Entry>,
    configured: &HashSet<String>,
) -> (Vec<Entry>, Option<String>) {
    if candidates.is_empty() || configured.is_empty() {
        return (candidates, None);
    }
    let flag = if kind == Kind::Cask {
        "--cask"
    } else {
        "--formula"
    };
    let mut args = vec!["info", "--json=v2", flag];
    // Listing output is untrusted: never pass anything option-like to brew.
    args.extend(
        candidates
            .iter()
            .map(|entry| entry.id.as_str())
            .filter(|id| valid_brew_package(id)),
    );
    if args.len() == 3 {
        return (candidates, None);
    }
    match list_stdout("brew", &args).as_deref().and_then(info_names) {
        Some(names) => (drop_aliased(candidates, &names, configured), None),
        None => (
            candidates,
            Some(format!(
                "note: could not resolve Homebrew aliases for {}; entries configured under an alias may be listed",
                kind.heading().to_ascii_lowercase()
            )),
        ),
    }
}

fn plain_entries(names: Vec<String>) -> Vec<Entry> {
    names
        .into_iter()
        .map(|name| Entry {
            label: name.clone(),
            id: name,
        })
        .collect()
}

/// Lists installed packages of `kind`, or why that kind was skipped.
fn installed(kind: Kind) -> Result<Vec<Entry>, String> {
    let (program, args): (&str, &[&str]) = match kind {
        Kind::Formula => ("brew", &["leaves", "--installed-on-request"]),
        Kind::Cask => ("brew", &["list", "--cask"]),
        Kind::Mas => ("mas", &["list"]),
        Kind::Vscode => ("code", &["--list-extensions"]),
        Kind::Tap => ("brew", &["tap"]),
        Kind::Whalebrew => ("whalebrew", &["list"]),
    };
    if !have(program) {
        return Err(format!("{program} not installed"));
    }
    let stdout = list_stdout(program, args)
        .ok_or_else(|| format!("`{program} {}` failed", args.join(" ")))?;
    Ok(match kind {
        Kind::Formula | Kind::Cask => plain_entries(parse_names(&stdout)),
        Kind::Mas => parse_mas_apps(&stdout)
            .into_iter()
            .map(|(id, label)| Entry { id, label })
            .collect(),
        Kind::Vscode => {
            let mut ids: Vec<String> = parse_vscode_extensions(&stdout).into_iter().collect();
            ids.sort();
            plain_entries(ids)
        }
        // Homebrew's own taps need no config entry.
        Kind::Tap => plain_entries(
            parse_names(&stdout)
                .into_iter()
                .filter(|tap| {
                    !["homebrew/core", "homebrew/cask"]
                        .iter()
                        .any(|own| tap.eq_ignore_ascii_case(own))
                })
                .collect(),
        ),
        Kind::Whalebrew => plain_entries(
            parse_whalebrew_list(&stdout)
                .into_iter()
                .filter(|(command, image)| {
                    (command.as_str(), image.as_str()) != ("COMMAND", "IMAGE")
                })
                .map(|(_, image)| image)
                .collect(),
        ),
    })
}

/// The adopt command for `entry`, or `None` when manul would reject its id.
fn adopt_command(kind: Kind, entry: &Entry) -> Option<String> {
    let valid = match kind {
        Kind::Mas => valid_mas_id(&entry.id),
        Kind::Vscode => valid_vscode_extension(&entry.id),
        Kind::Tap => valid_brew_tap(&entry.id),
        Kind::Whalebrew => valid_whalebrew_image(&entry.id),
        Kind::Formula | Kind::Cask => valid_brew_package(&entry.id),
    };
    valid.then(|| format!("manul brew install {} {}", kind.install_type(), entry.id))
}

fn render(sections: &[Section], notes: &[String]) -> String {
    let mut out = String::new();
    let mut total = 0;
    for section in sections {
        match section {
            Section::Drift(_, entries) if entries.is_empty() => {}
            Section::Drift(kind, entries) => {
                total += entries.len();
                out.push_str(&format!("{} ({}):\n", kind.heading(), entries.len()));
                let width = entries
                    .iter()
                    .map(|e| e.label.chars().count())
                    .max()
                    .unwrap_or(0);
                for entry in entries {
                    match adopt_command(*kind, entry) {
                        Some(command) => out.push_str(&format!(
                            "  {:width$}  {command}\n",
                            entry.label,
                            width = width
                        )),
                        None => out.push_str(&format!(
                            "  {}  (name not accepted by manul)\n",
                            entry.label
                        )),
                    }
                }
            }
            Section::Skipped(kind, reason) => {
                out.push_str(&format!("{}: skipped — {reason}\n", kind.heading()));
            }
        }
    }
    for note in notes {
        out.push_str(note);
        out.push('\n');
    }
    let skipped = sections
        .iter()
        .any(|section| matches!(section, Section::Skipped(..)));
    if total == 0 && skipped {
        out.push_str("No drift found in the checked kinds; the skipped ones were not compared.\n");
    } else if total == 0 {
        out.push_str("No drift found: every installed package is in the [brew] config.\n");
    } else {
        out.push_str(&format!(
            "{total} installed package{} not in the [brew] config.\n",
            if total == 1 { " is" } else { "s are" }
        ));
    }
    out
}

/// `manul brew drift`. Exits 0 whenever Homebrew is available: drift is
/// informational, and a missing companion tool only skips its kind.
pub(crate) fn drift_command(config: &Config) -> Result<i32, String> {
    if !have("brew") {
        return Err("error: brew is not installed".into());
    }
    let mut sections = Vec::new();
    let mut notes = Vec::new();
    for kind in Kind::ALL {
        let configured = configured_keys(config, kind);
        match installed(kind) {
            Ok(entries) => {
                let mut drift = unconfigured(kind, entries, &configured);
                if matches!(kind, Kind::Formula | Kind::Cask) {
                    let (rest, note) = resolve_aliases(kind, drift, &configured);
                    drift = rest;
                    notes.extend(note);
                }
                sections.push(Section::Drift(kind, drift));
            }
            Err(reason) => sections.push(Section::Skipped(kind, reason)),
        }
    }
    print!("{}", render(&sections, &notes));
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(names: &[&str]) -> Vec<Entry> {
        plain_entries(names.iter().map(|n| (*n).to_owned()).collect())
    }
    fn ids(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.id.as_str()).collect()
    }

    #[test]
    fn parses_listings() {
        assert_eq!(
            parse_names("htop\n\n tw93/tap/mole \n"),
            ["htop", "tw93/tap/mole"]
        );
        assert_eq!(
            parse_mas_apps(
                "497799835  Xcode            (15.0)\n1295203466  Microsoft Remote Desktop  (10.9.5)\nNo installed apps\n"
            ),
            [
                ("497799835".to_owned(), "Xcode".to_owned()),
                (
                    "1295203466".to_owned(),
                    "Microsoft Remote Desktop".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn drift_matches_short_names_case_and_legacy_entries() {
        let config = Config {
            brew_brews: vec!["tw93/tap/mole".into(), "FFmpeg".into()],
            legacy_brew_packages: vec!["docker".into()],
            brew_casks: vec!["visual-studio-code".into()],
            ..Config::default()
        };
        let formulae = unconfigured(
            Kind::Formula,
            entries(&["mole", "ffmpeg", "htop", "docker"]),
            &configured_keys(&config, Kind::Formula),
        );
        assert_eq!(ids(&formulae), ["htop"]);
        let casks = unconfigured(
            Kind::Cask,
            entries(&["docker", "iterm2", "visual-studio-code"]),
            &configured_keys(&config, Kind::Cask),
        );
        assert_eq!(ids(&casks), ["iterm2"]);
    }

    #[test]
    fn init_packages_count_as_configured() {
        let config = Config {
            init_brew_formulas: vec!["mo|tw93/tap/mole".into()],
            init_brew_casks: vec!["codex|codex".into()],
            ..Config::default()
        };
        let formulae = unconfigured(
            Kind::Formula,
            entries(&["mole", "htop"]),
            &configured_keys(&config, Kind::Formula),
        );
        assert_eq!(ids(&formulae), ["htop"]);
        let casks = unconfigured(
            Kind::Cask,
            entries(&["codex", "iterm2"]),
            &configured_keys(&config, Kind::Cask),
        );
        assert_eq!(ids(&casks), ["iterm2"]);
    }

    #[test]
    fn drift_matches_mas_ids_and_vscode_ids_without_versions() {
        let config = Config {
            brew_mas: vec!["497799835".into()],
            brew_vscode: vec!["EditorConfig.EditorConfig@0.16.0".into()],
            ..Config::default()
        };
        let mas = unconfigured(
            Kind::Mas,
            vec![
                Entry {
                    id: "497799835".into(),
                    label: "Xcode".into(),
                },
                Entry {
                    id: "409183694".into(),
                    label: "Keynote".into(),
                },
            ],
            &configured_keys(&config, Kind::Mas),
        );
        assert_eq!(ids(&mas), ["409183694"]);
        let vscode = unconfigured(
            Kind::Vscode,
            entries(&["editorconfig.editorconfig", "rust-lang.rust-analyzer"]),
            &configured_keys(&config, Kind::Vscode),
        );
        assert_eq!(ids(&vscode), ["rust-lang.rust-analyzer"]);
    }

    #[test]
    fn aliases_and_old_names_count_as_configured() {
        let names = info_names(
            r#"{"formulae":[
                {"name":"python@3.13","full_name":"python@3.13","aliases":["python3","python"],"oldnames":[]},
                {"name":"htop","full_name":"htop","aliases":[],"oldnames":[]}
              ],
              "casks":[{"token":"iterm2","full_token":"iterm2","old_tokens":["iterm"]}]}"#,
        )
        .unwrap();
        let configured: HashSet<String> = ["python3".into(), "iterm".into()].into();
        assert_eq!(
            ids(&drop_aliased(
                entries(&["python@3.13", "htop", "iterm2"]),
                &names,
                &configured
            )),
            ["htop"]
        );
        assert!(info_names("not json").is_none());
        assert!(info_names(r#"{"formulae":[]}"#).is_none());
    }

    #[test]
    fn renders_adopt_commands_skips_and_totals() {
        let sections = vec![
            Section::Drift(Kind::Formula, entries(&["htop"])),
            Section::Drift(Kind::Cask, Vec::new()),
            Section::Drift(
                Kind::Mas,
                vec![Entry {
                    id: "497799835".into(),
                    label: "Xcode".into(),
                }],
            ),
            Section::Skipped(Kind::Vscode, "code not installed".into()),
        ];
        let out = render(&sections, &[]);
        assert!(
            out.contains("Formulae (1):\n  htop  manul brew install brew htop\n"),
            "{out}"
        );
        assert!(!out.contains("Casks"), "{out}");
        assert!(
            out.contains("  Xcode  manul brew install mas 497799835\n"),
            "{out}"
        );
        assert!(
            out.contains("VS Code extensions: skipped — code not installed\n"),
            "{out}"
        );
        assert!(
            out.ends_with("2 installed packages are not in the [brew] config.\n"),
            "{out}"
        );
    }

    #[test]
    fn renders_non_ascii_labels_aligned() {
        // GitHub issue #431: padding used the UTF-8 byte length.
        let app = |id: &str, label: &str| Entry {
            id: id.into(),
            label: label.into(),
        };
        let out = render(
            &[Section::Drift(
                Kind::Mas,
                vec![app("1", "Térképek"), app("2", "Xcode")],
            )],
            &[],
        );
        assert!(
            out.contains("  Térképek  manul brew install mas 1\n"),
            "{out}"
        );
        assert!(
            out.contains("  Xcode     manul brew install mas 2\n"),
            "{out}"
        );
    }

    #[test]
    fn no_drift_message_mentions_skipped_kinds() {
        let out = render(
            &[
                Section::Drift(Kind::Formula, Vec::new()),
                Section::Skipped(Kind::Cask, "`brew list --cask` failed".into()),
            ],
            &[],
        );
        assert!(!out.contains("every installed package"), "{out}");
        assert!(
            out.ends_with(
                "No drift found in the checked kinds; the skipped ones were not compared.\n"
            ),
            "{out}"
        );
    }

    #[test]
    fn renders_invalid_names_without_command_and_no_drift_message() {
        let out = render(&[Section::Drift(Kind::Formula, entries(&["-bad"]))], &[]);
        assert!(
            out.contains("  -bad  (name not accepted by manul)\n"),
            "{out}"
        );
        assert!(!out.contains("manul brew install"), "{out}");
        let out = render(&[Section::Drift(Kind::Formula, Vec::new())], &[]);
        assert!(out.contains("No drift found"), "{out}");
    }
}
