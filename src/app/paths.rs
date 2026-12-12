use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Whether `path`, with symlinks resolved (as written when that fails), lies
/// below one of `prefixes` or contains one of the consecutive component
/// sequences in `markers` (e.g. `["pipx", "venvs"]`).
pub(crate) fn resolves_into(path: &Path, prefixes: &[PathBuf], markers: &[&[&str]]) -> bool {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let components: Vec<_> = resolved.components().map(|c| c.as_os_str()).collect();
    prefixes.iter().any(|prefix| resolved.starts_with(prefix))
        || markers.iter().any(|marker| {
            !marker.is_empty()
                && components
                    .windows(marker.len())
                    .any(|window| window.iter().zip(marker.iter()).all(|(c, m)| c == m))
        })
}

/// The file a write to `dest` should replace: a symlinked `dest` resolves to
/// its target so the link itself is preserved.
pub(crate) fn resolve_write_target(dest: &Path) -> io::Result<PathBuf> {
    match fs::symlink_metadata(dest) {
        Ok(meta) if meta.file_type().is_symlink() => fs::canonicalize(dest),
        _ => Ok(dest.to_path_buf()),
    }
}

/// Replaces `dest` with `content` atomically: a synced temp file in the same
/// directory is renamed over the (symlink-resolved) target. An existing
/// target keeps its permissions; a new one gets 0644 on Unix.
pub(crate) fn write_atomic(dest: &Path, content: &[u8]) -> io::Result<()> {
    let target = resolve_write_target(dest)?;
    let parent = match target.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    fs::create_dir_all(&parent)?;
    let permissions = match fs::metadata(&target) {
        Ok(meta) => Some(meta.permissions()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let mut temp = tempfile::Builder::new()
        .prefix(".manul-write-")
        .tempfile_in(&parent)?;
    temp.write_all(content)?;
    temp.as_file().sync_all()?;
    let permissions = match permissions {
        Some(permissions) => permissions,
        None => default_permissions(temp.as_file())?,
    };
    temp.as_file().set_permissions(permissions)?;
    temp.persist(&target).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(unix)]
fn default_permissions(_file: &fs::File) -> io::Result<fs::Permissions> {
    use std::os::unix::fs::PermissionsExt;
    Ok(fs::Permissions::from_mode(0o644))
}

#[cfg(not(unix))]
fn default_permissions(file: &fs::File) -> io::Result<fs::Permissions> {
    Ok(file.metadata()?.permissions())
}

/// Creates `path` as a new file holding `content`, returning `false` without
/// touching anything when the name is already taken. The exclusive create
/// never follows a symlink, so a dangling link counts as taken instead of
/// having its target created.
pub(crate) fn create_new_file(path: &Path, content: &[u8]) -> io::Result<bool> {
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => file.write_all(content).map(|()| true),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e),
    }
}

/// Reads `path` for line matching; a missing file reads as empty, any other
/// error is reported.
fn read_for_lines(path: &Path) -> Result<Vec<u8>, String> {
    match fs::read(path) {
        Ok(bytes) => Ok(bytes),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn bytes_contain_line(bytes: &[u8], line: &str) -> bool {
    bytes
        .split(|&b| b == b'\n')
        .any(|candidate| candidate.strip_suffix(b"\r").unwrap_or(candidate) == line.as_bytes())
}

/// Reports whether `path` already holds `line` on its own line, without
/// writing anything. A missing file holds no lines.
pub(crate) fn contains_line(path: &Path, line: &str) -> Result<bool, String> {
    read_for_lines(path).map(|bytes| bytes_contain_line(&bytes, line))
}

/// Appends `line` to `path` on its own line unless an identical line is
/// already present. A missing file is created; any other read error is
/// reported rather than treated as empty, so the line is never re-appended to
/// a file that merely could not be read.
pub(crate) fn append_line_once(path: &Path, line: &str) -> Result<(), String> {
    let existing = read_for_lines(path)?;
    if bytes_contain_line(&existing, line) {
        return Ok(());
    }
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let separator = if existing.is_empty() || existing.ends_with(b"\n") {
        ""
    } else {
        "\n"
    };
    writeln!(file, "{separator}{line}").map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_new_file_creates_once_and_keeps_existing_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new.conf");
        assert!(create_new_file(&path, b"first").unwrap());
        assert!(!create_new_file(&path, b"second").unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), "first");
    }

    #[cfg(unix)]
    #[test]
    fn create_new_file_never_writes_through_a_dangling_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("elsewhere");
        let link = dir.path().join("link.conf");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(!create_new_file(&link, b"template").unwrap());
        assert!(fs::symlink_metadata(&target).is_err());
    }

    #[test]
    fn appends_on_its_own_line_when_file_lacks_trailing_newline() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".zprofile");
        fs::write(&path, "alias ll=ls").unwrap();
        append_line_once(&path, "export PATH=x").unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "alias ll=ls\nexport PATH=x\n"
        );
    }

    #[test]
    fn appends_exactly_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".zprofile");
        append_line_once(&path, "export PATH=x").unwrap();
        append_line_once(&path, "export PATH=x").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "export PATH=x\n");
    }

    #[test]
    fn non_utf8_file_is_still_matched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".zprofile");
        fs::write(&path, b"# \xff\nexport PATH=x\n").unwrap();
        append_line_once(&path, "export PATH=x").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"# \xff\nexport PATH=x\n");
    }

    #[cfg(unix)]
    #[test]
    fn have_and_find_in_path_agree_on_non_executable_files() {
        use crate::app::test_support::{EnvVarGuard, lock_path_env};
        use crate::runner::{find_in_path, have};
        use std::os::unix::fs::PermissionsExt;
        let _lock = lock_path_env();
        let dir = tempfile::tempdir().unwrap();
        let tool = dir.path().join("manul-test-tool");
        fs::write(&tool, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o644)).unwrap();
        let _path = EnvVarGuard::set("PATH", dir.path().into());
        assert!(!have("manul-test-tool"));
        assert!(find_in_path("manul-test-tool").is_none());
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(have("manul-test-tool"));
        assert_eq!(find_in_path("manul-test-tool"), Some(tool));
    }

    #[test]
    fn contains_line_never_creates_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".zprofile");
        assert!(!contains_line(&path, "export PATH=x").unwrap());
        assert!(!path.exists());
        fs::write(&path, "export PATH=x\r\n").unwrap();
        assert!(contains_line(&path, "export PATH=x").unwrap());
    }

    #[test]
    fn read_errors_other_than_not_found_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".zprofile");
        fs::create_dir(&path).unwrap();
        assert!(append_line_once(&path, "export PATH=x").is_err());
    }
}
