//! Subcommands that run instead of the update steps.

pub(crate) mod agents;
pub(crate) mod brew;
pub(crate) mod config;
pub(crate) mod drift;
pub(crate) mod project;
pub(crate) mod rollback;
pub(crate) mod skills;

/// Parses the options after a subcommand that accepts only `-n|--dry-run`,
/// returning whether a dry run was requested; anything else is an error
/// followed by `usage`.
pub(crate) fn parse_dry_run(args: &[String], usage: &str) -> Result<bool, String> {
    let mut dry_run = false;
    for arg in args {
        match arg.as_str() {
            "-n" | "--dry-run" => dry_run = true,
            a => return Err(format!("error: unknown argument {a}\n{usage}")),
        }
    }
    Ok(dry_run)
}

#[cfg(test)]
mod tests {
    use super::parse_dry_run;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn parse_dry_run_accepts_only_the_dry_run_flag() {
        assert_eq!(parse_dry_run(&args(&[]), "usage"), Ok(false));
        assert_eq!(parse_dry_run(&args(&["-n"]), "usage"), Ok(true));
        assert_eq!(
            parse_dry_run(&args(&["--dry-run", "-n"]), "usage"),
            Ok(true)
        );
        assert_eq!(
            parse_dry_run(&args(&["-n", "--force"]), "usage: x"),
            Err("error: unknown argument --force\nusage: x".to_owned())
        );
    }
}
