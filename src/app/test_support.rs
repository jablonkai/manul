use std::env;
use std::ffi::OsString;
use std::path::Path;

// `PATH` (and any test-control env var read by a fake executable placed
// on it) is process-global, so every test in `app` that mutates it —
// these brew-inventory tests (#123) and `installer_trust_boundary`'s
// tests (#121) alike — must serialize against every other one through
// this single shared lock, not a private per-module lock, or they can
// clobber each other's PATH while running concurrently on other threads.
#[cfg(unix)]
pub(crate) static PATH_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Restores a process environment variable to its prior value (or
/// removes it) when dropped, even if the test panics on an assertion.
#[cfg(unix)]
pub(crate) struct EnvVarGuard {
    key: &'static str,
    original: Option<OsString>,
}

#[cfg(unix)]
impl EnvVarGuard {
    pub(crate) fn set(key: &'static str, value: OsString) -> Self {
        let original = env::var_os(key);
        unsafe { env::set_var(key, value) };
        Self { key, original }
    }
}

#[cfg(unix)]
impl Drop for EnvVarGuard {
    fn drop(&mut self) {
        match self.original.take() {
            Some(v) => unsafe { env::set_var(self.key, v) },
            None => unsafe { env::remove_var(self.key) },
        }
    }
}

#[cfg(unix)]
pub(crate) fn prepend_to_path(bin_dir: &Path) -> OsString {
    let mut paths = vec![bin_dir.to_path_buf()];
    if let Some(current) = env::var_os("PATH") {
        paths.extend(env::split_paths(&current));
    }
    env::join_paths(paths).unwrap()
}
