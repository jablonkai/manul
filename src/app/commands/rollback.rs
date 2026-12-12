use crate::app::commands::parse_dry_run;
use crate::app::steps::self_update::rollback;
use crate::config::Config;

const SELF_USAGE: &str = "usage: manul self rollback [-n|--dry-run]";

/// `manul self rollback`: restores the previous binary kept as
/// `<manul_install_path>.bak` by the last self-update, verifies it with
/// `--version` and reports the version rolled back to.
pub(crate) fn self_command(config: &Config, args: &[String]) -> Result<i32, String> {
    if args.first().map(String::as_str) != Some("rollback") {
        return Err(SELF_USAGE.into());
    }
    let dry_run = parse_dry_run(&args[1..], SELF_USAGE)?;
    let install = &config.manul_install_path;
    let (backup, version) = rollback(install, dry_run).map_err(|e| format!("error: {e}"))?;
    if dry_run {
        println!(
            "[dry-run] would restore manul {version} from {} over {}",
            backup.display(),
            install.display()
        );
    } else {
        println!(
            "manul: rolled back {} to manul {version} (from {})",
            install.display(),
            backup.display()
        );
    }
    Ok(0)
}
