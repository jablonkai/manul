use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::{env, fs};

/// Returns the first `PATH` entry containing an executable named `program`.
pub(crate) fn find_in_path(program: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?)
        .map(|dir| dir.join(program))
        .find(|path| path.is_file())
}

/// Appends `line` to `path` on its own line unless an identical line is
/// already present. A missing file is created; any other read error is
/// reported rather than treated as empty, so the line is never re-appended to
/// a file that merely could not be read.
pub(crate) fn append_line_once(path: &Path, line: &str) -> Result<(), String> {
    let existing = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    if existing
        .split(|&b| b == b'\n')
        .any(|candidate| candidate.strip_suffix(b"\r").unwrap_or(candidate) == line.as_bytes())
    {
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

    #[test]
    fn read_errors_other_than_not_found_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".zprofile");
        fs::create_dir(&path).unwrap();
        assert!(append_line_once(&path, "export PATH=x").is_err());
    }
}
