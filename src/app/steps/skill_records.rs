//! Records of the global skill directories manul installed or updated, so
//! skills dropped from the config can be reported and, on request, pruned.
//!
//! Each record lives in `<config dir>/synced-skills/<sha256(path)>` and holds
//! the tree hash of the skill directory after manul's last install or update,
//! a newline, and the directory path.

use crate::app::download::{hex, sha256_hex};
use crate::app::steps::prune::{PruneCandidate, prune};
use crate::config::Config;
use crate::runner::Runner;
use crate::skills;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

/// Directory (inside the manul config dir) holding the skill records.
pub(crate) const SKILL_STATE_DIR: &str = "synced-skills";

/// Written by manul into pinned skills; not part of the skill's content.
const IGNORED_TOP_LEVEL: &str = ".manul-version";

fn record_path(skill_dir: &Path, state_dir: &Path) -> PathBuf {
    state_dir.join(sha256_hex(skill_dir.as_os_str().as_encoded_bytes()))
}

fn feed(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update((bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

/// Lets [`io::copy`] write into a hasher.
struct HashWriter<'a>(&'a mut Sha256);

impl Write for HashWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Hashes a regular file like [`feed`], without holding it in memory. The open
/// neither follows a symlink nor blocks, in case the entry was swapped since
/// it was listed.
fn feed_file(hasher: &mut Sha256, path: &Path) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    hasher.update(meta.len().to_le_bytes());
    let copied = io::copy(&mut file.take(meta.len()), &mut HashWriter(hasher))?;
    if copied != meta.len() {
        return Err(io::Error::other("file changed while it was read"));
    }
    Ok(())
}

fn hash_dir(hasher: &mut Sha256, dir: &Path, rel: &Path) -> io::Result<()> {
    let mut entries = fs::read_dir(dir)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name();
        if rel.as_os_str().is_empty() && name == IGNORED_TOP_LEVEL {
            continue;
        }
        let rel = rel.join(&name);
        let path = entry.path();
        let kind = fs::symlink_metadata(&path)?.file_type();
        feed(hasher, rel.as_os_str().as_encoded_bytes());
        if kind.is_symlink() {
            hasher.update(b"l");
            feed(hasher, fs::read_link(&path)?.as_os_str().as_encoded_bytes());
        } else if kind.is_dir() {
            hasher.update(b"d");
            hash_dir(hasher, &path, &rel)?;
            hasher.update(b"e");
        } else if kind.is_file() {
            hasher.update(b"f");
            feed_file(hasher, &path)?;
        } else {
            // A FIFO, socket or device: reading one could block forever.
            hasher.update(b"s");
        }
    }
    Ok(())
}

/// Hash of every entry below `dir` (names, file contents and symlink
/// targets; symlinks are never followed and special files never read),
/// ignoring manul's pin marker.
pub(crate) fn tree_hash(dir: &Path) -> io::Result<String> {
    let mut hasher = Sha256::new();
    hash_dir(&mut hasher, dir, Path::new(""))?;
    Ok(hex(&hasher.finalize()))
}

/// Records the current content of `skill_dir` as what manul last installed.
/// `hash` is its [`tree_hash`] when the caller already has it. A record that
/// is already up to date is not rewritten.
pub(crate) fn record_skill(
    skill_dir: &Path,
    hash: Option<String>,
    state_dir: &Path,
) -> io::Result<()> {
    let Some(shown) = skill_dir.to_str() else {
        return Err(io::Error::other("path is not valid UTF-8"));
    };
    let hash = match hash {
        Some(hash) => hash,
        None => tree_hash(skill_dir)?,
    };
    let file = record_path(skill_dir, state_dir);
    let record = format!("{hash}\n{shown}");
    if fs::read_to_string(&file).is_ok_and(|current| current == record) {
        return Ok(());
    }
    fs::create_dir_all(state_dir)?;
    fs::write(file, record)
}

/// One recorded skill directory.
struct Record {
    file: PathBuf,
    hash: String,
    dir: PathBuf,
}

fn records(state_dir: &Path) -> io::Result<Vec<Record>> {
    let entries = match fs::read_dir(state_dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    for entry in entries {
        let file = entry?.path();
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        let Some((hash, dir)) = text.split_once('\n') else {
            continue;
        };
        let dir = PathBuf::from(dir);
        // Ignore anything not written by `record_skill`.
        if !dir.is_absolute() || record_path(&dir, state_dir) != file {
            continue;
        }
        out.push(Record {
            file,
            hash: hash.trim().to_owned(),
            dir,
        });
    }
    Ok(out)
}

/// A skill directory manul installed that is no longer configured.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct OrphanedSkill {
    pub(crate) dir: PathBuf,
    /// False while the directory still holds exactly what manul last
    /// installed or updated.
    pub(crate) edited: bool,
    record: PathBuf,
}

impl OrphanedSkill {
    pub(crate) fn name(&self) -> String {
        self.dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

/// Recorded skill directories that still exist but are not in `configured`
/// (the directories the current config installs to), sorted by path.
pub(crate) fn orphaned_skills(
    configured: &HashSet<PathBuf>,
    state_dir: &Path,
) -> io::Result<Vec<OrphanedSkill>> {
    let mut out = Vec::new();
    for record in records(state_dir)? {
        if configured.contains(&record.dir) {
            continue;
        }
        let is_dir = fs::symlink_metadata(&record.dir).is_ok_and(|m| m.is_dir());
        if !is_dir || !record.dir.join("SKILL.md").is_file() {
            continue;
        }
        let edited = tree_hash(&record.dir).map_or(true, |h| h != record.hash);
        out.push(OrphanedSkill {
            dir: record.dir,
            edited,
            record: record.file,
        });
    }
    out.sort_by(|a, b| a.dir.cmp(&b.dir));
    Ok(out)
}

/// The global skill directories the current config installs to, or why that
/// cannot be told (an unknown group or conflicting entries would make
/// configured skills look orphaned).
pub(crate) fn configured_skill_dirs(
    config: &Config,
    home: &Path,
) -> Result<HashSet<PathBuf>, String> {
    let resolved = skills::resolve(&config.groups, &config.enabled_groups, &config.extra_skills);
    if !resolved.unknown_groups.is_empty() || !resolved.conflicts.is_empty() {
        return Err("the skill config has unknown groups or conflicting entries".into());
    }
    let (targets, _) = skills::skill_targets(&config.skill_targets, home, false);
    let names: Vec<&str> = resolved
        .github
        .iter()
        .map(|s| skills::skill_name(&s.path))
        .chain(resolved.android.iter().map(|n| skills::skill_name(n)))
        .collect();
    Ok(targets
        .iter()
        .filter_map(|t| t.dir.as_ref())
        .flat_map(|dir| names.iter().map(|n| dir.join(n)))
        .collect())
}

/// Whether `dir` lies strictly beneath `home` without any `..` component.
fn beneath_home(dir: &Path, home: &Path) -> bool {
    dir.strip_prefix(home).is_ok_and(|rel| {
        !rel.as_os_str().is_empty() && rel.components().all(|c| matches!(c, Component::Normal(_)))
    })
}

/// `manul skills prune`: deletes recorded skill directories that are no
/// longer configured and unmodified since manul last installed or updated
/// them. Edited directories, symlinks and anything outside `home` are left in
/// place and reported. Records of directories that are already gone are
/// dropped.
pub(crate) fn prune_skills(
    runner: &mut Runner,
    home: &Path,
    configured: &HashSet<PathBuf>,
    state_dir: &Path,
) {
    if !runner.dry_run
        && let Ok(all) = records(state_dir)
    {
        for record in all {
            // Any other error (e.g. permission denied, an unmounted volume)
            // says nothing about the directory: keep its record.
            if matches!(fs::symlink_metadata(&record.dir), Err(e) if e.kind() == io::ErrorKind::NotFound)
            {
                let _ = fs::remove_file(&record.file);
            }
        }
    }
    let candidates = orphaned_skills(configured, state_dir)
        .map(|orphans| {
            orphans
                .into_iter()
                .map(|orphan| {
                    let dir = &orphan.dir;
                    let keep = if !beneath_home(dir, home) {
                        Some(format!(
                            "{} is outside the home directory; left in place",
                            dir.display()
                        ))
                    } else if orphan.edited {
                        Some(format!(
                            "{} edited since manul last installed it; left in place",
                            dir.display()
                        ))
                    } else {
                        None
                    };
                    PruneCandidate {
                        label: format!("skill {}", orphan.name()),
                        keep,
                        path: orphan.dir,
                        record: orphan.record,
                    }
                })
                .collect()
        })
        .map_err(|e| format!("{}: {e}", state_dir.display()));
    prune(runner, "skills", candidates, |dir| fs::remove_dir_all(dir));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(root: &Path, name: &str) -> PathBuf {
        let dir = root.join(name);
        fs::create_dir_all(dir.join("refs")).unwrap();
        fs::write(dir.join("SKILL.md"), "skill").unwrap();
        fs::write(dir.join("refs/a.md"), "a").unwrap();
        dir
    }

    #[test]
    fn tree_hash_tracks_content_but_ignores_the_pin_marker() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = skill(tmp.path(), "s");
        let before = tree_hash(&dir).unwrap();
        fs::write(dir.join(IGNORED_TOP_LEVEL), "v1").unwrap();
        assert_eq!(tree_hash(&dir).unwrap(), before);
        fs::write(dir.join("refs/a.md"), "edited").unwrap();
        assert_ne!(tree_hash(&dir).unwrap(), before);
    }

    #[test]
    fn tree_hash_format_is_stable() {
        // Existing records hold this hash: a change would make every
        // recorded skill look edited.
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("SKILL.md"), "skill").unwrap();
        assert_eq!(
            tree_hash(tmp.path()).unwrap(),
            "aba0c5413dbe5181c67790f13bd88582592f06e6f377c8d46924f0ce42d8e75b"
        );
    }

    #[cfg(unix)]
    #[test]
    fn tree_hash_never_reads_special_files() {
        use std::os::unix::ffi::OsStrExt;
        let tmp = tempfile::tempdir().unwrap();
        let dir = skill(tmp.path(), "s");
        let before = tree_hash(&dir).unwrap();
        let fifo = dir.join("fifo");
        let c_path = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // SAFETY: `c_path` is a valid NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
        // On a thread, so that a blocking read fails instead of hanging.
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || tx.send(tree_hash(&dir)));
        let hash = rx
            .recv_timeout(std::time::Duration::from_secs(20))
            .expect("hashing a FIFO must not block")
            .unwrap();
        assert_ne!(hash, before);
        assert!(feed_file(&mut Sha256::new(), &fifo).is_err());
    }

    #[test]
    fn unchanged_record_is_not_rewritten() {
        use std::time::{Duration, SystemTime};
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path().join("state");
        let dir = skill(tmp.path(), "s");
        record_skill(&dir, None, &state).unwrap();
        let file = record_path(&dir, &state);
        let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let handle = fs::OpenOptions::new().write(true).open(&file).unwrap();
        handle.set_modified(old).unwrap();
        let modified = || fs::metadata(&file).unwrap().modified().unwrap();

        record_skill(&dir, Some(tree_hash(&dir).unwrap()), &state).unwrap();
        assert_eq!(modified(), old);
        // A known hash is used as is; a changed or missing record is written.
        record_skill(&dir, Some("other".into()), &state).unwrap();
        assert!(fs::read_to_string(&file).unwrap().starts_with("other\n"));
        assert_ne!(modified(), old);
        fs::remove_file(&file).unwrap();
        record_skill(&dir, None, &state).unwrap();
        assert!(file.is_file());
    }

    #[test]
    fn reports_only_recorded_unconfigured_skills() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path().join("state");
        let kept = skill(tmp.path(), "kept");
        let dropped = skill(tmp.path(), "dropped");
        let edited = skill(tmp.path(), "edited");
        let _unrecorded = skill(tmp.path(), "manual");
        let gone = tmp.path().join("gone");
        for dir in [&kept, &dropped, &edited] {
            record_skill(dir, None, &state).unwrap();
        }
        fs::create_dir_all(&gone).unwrap();
        fs::write(gone.join("SKILL.md"), "x").unwrap();
        record_skill(&gone, None, &state).unwrap();
        fs::remove_dir_all(&gone).unwrap();
        fs::write(edited.join("SKILL.md"), "local edit").unwrap();

        let configured = HashSet::from([kept.clone()]);
        let orphans = orphaned_skills(&configured, &state).unwrap();
        let summary: Vec<_> = orphans.iter().map(|o| (o.name(), o.edited)).collect();
        assert_eq!(
            summary,
            vec![("dropped".to_owned(), false), ("edited".to_owned(), true)]
        );
    }

    #[test]
    fn prune_removes_unmodified_orphans_only() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let state = tmp.path().join("state");
        let skills = home.join(".claude/skills");
        let dropped = skill(&skills, "dropped");
        let edited = skill(&skills, "edited");
        let outside = skill(tmp.path(), "outside");
        for dir in [&dropped, &edited, &outside] {
            record_skill(dir, None, &state).unwrap();
        }
        fs::write(edited.join("refs/a.md"), "local edit").unwrap();

        let mut dry = Runner::new(true);
        prune_skills(&mut dry, &home, &HashSet::new(), &state);
        assert!(dropped.is_dir(), "dry run must not delete");

        let mut runner = Runner::new(false);
        prune_skills(&mut runner, &home, &HashSet::new(), &state);
        assert!(!runner.failed);
        assert!(!dropped.exists());
        assert!(edited.is_dir());
        assert!(outside.is_dir());
        assert!(!record_path(&dropped, &state).exists());
        // Its record is dropped once the directory is gone.
        let mut again = Runner::new(false);
        prune_skills(&mut again, &home, &HashSet::new(), &state);
        assert_eq!(
            orphaned_skills(&HashSet::new(), &state)
                .unwrap()
                .iter()
                .map(OrphanedSkill::name)
                .collect::<Vec<_>>(),
            vec!["edited".to_owned(), "outside".to_owned()]
        );
    }

    #[cfg(unix)]
    #[test]
    fn prune_drops_records_only_of_directories_that_are_gone() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path().join("state");
        let gone = skill(tmp.path(), "gone");
        record_skill(&gone, None, &state).unwrap();
        fs::remove_dir_all(&gone).unwrap();
        // Looking up a path below a regular file fails, but not with NotFound.
        let unreadable = skill(&tmp.path().join("parent"), "s");
        record_skill(&unreadable, None, &state).unwrap();
        fs::remove_dir_all(tmp.path().join("parent")).unwrap();
        fs::write(tmp.path().join("parent"), "file").unwrap();

        let mut runner = Runner::new(false);
        prune_skills(&mut runner, tmp.path(), &HashSet::new(), &state);
        assert!(!record_path(&gone, &state).exists());
        assert!(record_path(&unreadable, &state).is_file());
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_skill_dir_is_never_reported_or_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let state = tmp.path().join("state");
        let real = skill(tmp.path(), "real");
        let skills = home.join(".claude/skills");
        fs::create_dir_all(&skills).unwrap();
        let link = skills.join("linked");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        // A record for the link can only come from an earlier real install.
        fs::create_dir_all(&state).unwrap();
        fs::write(
            record_path(&link, &state),
            format!("{}\n{}", tree_hash(&real).unwrap(), link.display()),
        )
        .unwrap();
        let mut runner = Runner::new(false);
        prune_skills(&mut runner, &home, &HashSet::new(), &state);
        assert!(real.join("SKILL.md").is_file());
        assert!(fs::symlink_metadata(&link).is_ok());
    }
}
