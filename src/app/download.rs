use crate::skills::escape_control;
use sha2::{Digest, Sha256};
use std::process::{Command, Output, Stdio};

/// Arguments every `curl` download starts with: ignore the user's `.curlrc`
/// (`-q`, which curl honours only as the very first argument, so an
/// `insecure` or `proxy` line there cannot weaken the download), fail on HTTP
/// errors, stay quiet, follow redirects, and refuse anything but HTTPS (TLS
/// 1.2+) on the initial request and on every redirect hop. Every call site
/// uses these so a new download cannot miss the protocol restrictions. An
/// explicit `-K -` added later still reads its config from stdin.
pub(crate) const CURL_ARGS: [&str; 7] = [
    "-q",
    "-fsSL",
    "--proto",
    "=https",
    "--proto-redir",
    "=https",
    "--tlsv1.2",
];

/// [`CURL_ARGS`] joined for a generated shell script. None of them contain
/// characters the shell would interpret, so they need no quoting.
pub(crate) fn curl_shell_args() -> String {
    CURL_ARGS.join(" ")
}

/// Requests [`fetch_all`] runs at the same time.
const MAX_PARALLEL_FETCHES: usize = 8;

/// Runs `fetch` for every item on its own thread, a limited number at a time,
/// and returns the results in the order of `items`. `fetch` must not print,
/// so the caller's output stays deterministic.
pub(crate) fn fetch_all<T: Sync, R: Send>(items: &[T], fetch: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let fetch = &fetch;
    let mut results = Vec::with_capacity(items.len());
    for chunk in items.chunks(MAX_PARALLEL_FETCHES) {
        std::thread::scope(|scope| {
            let workers: Vec<_> = chunk
                .iter()
                .map(|item| scope.spawn(move || fetch(item)))
                .collect();
            results.extend(workers.into_iter().map(|worker| match worker.join() {
                Ok(result) => result,
                Err(panic) => std::panic::resume_unwind(panic),
            }));
        });
    }
    results
}

/// Downloads `url` into memory; `what` names it in error messages.
pub(crate) fn fetch_bytes(url: &str, what: &str, headers: &[&str]) -> Result<Vec<u8>, String> {
    let mut command = Command::new("curl");
    command.args(CURL_ARGS);
    for header in headers {
        command.args(["-H", header]);
    }
    let output = command
        .arg(url)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("could not download {what}: {e}"))?;
    if !output.status.success() {
        return Err(format!("could not download {what} ({})", output.status));
    }
    Ok(output.stdout)
}

/// Downloads a small text document (a release manifest or release metadata)
/// into memory; `what` names it in error messages.
pub(crate) fn fetch_text(url: &str, what: &str, headers: &[&str]) -> Result<String, String> {
    String::from_utf8(fetch_bytes(url, what, headers)?)
        .map_err(|_| format!("{what} is not valid UTF-8"))
}

/// Why a [`fetch_text_with_status`] download failed: the HTTP status when
/// the server answered, and a message that never contains a secret header.
#[derive(Debug)]
pub(crate) struct FetchError {
    pub(crate) status: Option<u16>,
    pub(crate) message: String,
}

/// The reason curl gave on stderr when no HTTP status explains a failure,
/// escaped for the terminal, or its exit status when it printed nothing.
fn curl_failure(output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    match stderr.lines().map(str::trim).rfind(|l| !l.is_empty()) {
        Some(reason) => escape_control(reason),
        None => output.status.to_string(),
    }
}

/// Whether `header` can be written as a quoted curl config value verbatim:
/// printable ASCII without quotes or backslashes.
fn is_config_safe(header: &str) -> bool {
    header
        .bytes()
        .all(|b| (0x20..0x7f).contains(&b) && b != b'"' && b != b'\\')
}

/// Splits curl output produced with `-w "\n%{http_code}"` into the body and
/// the HTTP status (`None` when no response was received).
fn split_status(stdout: &[u8]) -> (&[u8], Option<u16>) {
    let (body, code) = match stdout.iter().rposition(|&b| b == b'\n') {
        Some(at) => (&stdout[..at], &stdout[at + 1..]),
        None => (&stdout[..0], stdout),
    };
    let status = std::str::from_utf8(code)
        .ok()
        .and_then(|code| code.trim().parse::<u16>().ok())
        .filter(|&code| code != 0);
    (body, status)
}

/// Like [`fetch_text`], but reports the HTTP status of a failed request and
/// can send one `secret_header` (such as an `Authorization` header). The
/// secret is passed through curl's config on stdin, never on the command
/// line, so it cannot show up in process listings or logs.
pub(crate) fn fetch_text_with_status(
    url: &str,
    what: &str,
    headers: &[&str],
    secret_header: Option<&str>,
) -> Result<String, FetchError> {
    let body = fetch_bytes_with_status(url, what, headers, secret_header)?;
    String::from_utf8(body).map_err(|_| FetchError {
        status: None,
        message: format!("{what} is not valid UTF-8"),
    })
}

/// [`fetch_text_with_status`] for binary content such as a release asset.
pub(crate) fn fetch_bytes_with_status(
    url: &str,
    what: &str,
    headers: &[&str],
    secret_header: Option<&str>,
) -> Result<Vec<u8>, FetchError> {
    let failed = |status, message| FetchError { status, message };
    if secret_header.is_some_and(|h| !is_config_safe(h)) {
        return Err(failed(
            None,
            format!("could not download {what}: the access token contains unsupported characters"),
        ));
    }
    let mut command = Command::new("curl");
    command.args(CURL_ARGS);
    for header in headers {
        command.args(["-H", header]);
    }
    command.args(["-w", "\\n%{http_code}"]);
    if secret_header.is_some() {
        command.args(["-K", "-"]);
    }
    let mut child = command
        .arg(url)
        .stdin(if secret_header.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| failed(None, format!("could not download {what}: {e}")))?;
    if let (Some(header), Some(mut stdin)) = (secret_header, child.stdin.take()) {
        use std::io::Write;
        // The config is tiny, so writing it before reading the output cannot
        // block on a full pipe; dropping `stdin` closes it.
        let written = writeln!(stdin, "header = \"{header}\"");
        drop(stdin);
        if let Err(e) = written {
            // Reap curl, or it stays a zombie until manul exits.
            let _ = child.kill();
            let _ = child.wait();
            return Err(failed(None, format!("could not download {what}: {e}")));
        }
    }
    let output = child
        .wait_with_output()
        .map_err(|e| failed(None, format!("could not download {what}: {e}")))?;
    let (body, status) = split_status(&output.stdout);
    if !output.status.success() {
        let detail = match status {
            Some(code) => format!("HTTP {code}"),
            None => curl_failure(&output),
        };
        return Err(failed(
            status,
            format!("could not download {what} ({detail})"),
        ));
    }
    Ok(body.to_vec())
}

/// The lowercase hex SHA-256 digest of `bytes`.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// `bytes` in lowercase hex.
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.chars().all(|c| c.is_ascii_hexdigit())
}

/// The hash `pins` (`label|sha256` entries) configures for `label`.
pub(crate) fn configured_pin<'a>(pins: &'a [String], label: &str) -> Option<&'a str> {
    pins.iter().find_map(|x| {
        x.split_once('|')
            .filter(|(l, _)| *l == label)
            .map(|(_, h)| h)
    })
}

pub fn verify_sha(label: &str, bytes: &[u8], pins: &[String]) -> Result<(), String> {
    let Some(expected) = configured_pin(pins, label) else {
        return Ok(());
    };
    let actual = sha256_hex(bytes);
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(format!(
            "{label} installer checksum mismatch (expected {expected}, got {actual})"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curl_args_force_https_on_every_hop() {
        // GitHub issue #258: `-q` disables `.curlrc` only as the first argument.
        assert_eq!(CURL_ARGS[0], "-q");
        assert_eq!(CURL_ARGS.iter().filter(|a| **a == "-q").count(), 1);
        let joined = curl_shell_args();
        assert!(joined.starts_with("-q "), "{joined}");
        for flag in ["--proto =https", "--proto-redir =https", "--tlsv1.2"] {
            assert!(joined.contains(flag), "{joined}");
        }
        assert!(CURL_ARGS.iter().all(|a| {
            a.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-=.".contains(c))
        }));
    }

    #[test]
    fn write_out_status_is_split_from_the_body() {
        assert_eq!(
            split_status(b"{\"a\":1}\n200"),
            (&b"{\"a\":1}"[..], Some(200))
        );
        assert_eq!(
            split_status(b"line\nmore\n404"),
            (&b"line\nmore"[..], Some(404))
        );
        assert_eq!(split_status(b"\n000"), (&b""[..], None));
        assert_eq!(split_status(b""), (&b""[..], None));
    }

    #[test]
    fn secret_headers_must_be_quotable_config_values() {
        assert!(is_config_safe("Authorization: Bearer ghp_abc123"));
        for bad in ["a\"b", "a\\b", "a\nb", "a\rb", "\u{e9}"] {
            assert!(!is_config_safe(bad), "{bad:?}");
        }
    }

    #[test]
    fn fetch_all_runs_in_parallel_and_keeps_the_order() {
        use std::sync::{Condvar, Mutex};
        let started = Mutex::new(0);
        let changed = Condvar::new();
        let results = fetch_all(&[1, 2], |n| {
            let mut count = started.lock().unwrap();
            *count += 1;
            changed.notify_all();
            // Only returns early when the other fetch starts meanwhile.
            let timeout = std::time::Duration::from_secs(20);
            let (_count, wait) = changed
                .wait_timeout_while(count, timeout, |count| *count < 2)
                .unwrap();
            (*n, wait.timed_out())
        });
        assert_eq!(results, [(1, false), (2, false)]);

        let items: Vec<usize> = (0..MAX_PARALLEL_FETCHES * 2 + 1).collect();
        assert_eq!(fetch_all(&items, |n| *n), items);
        assert!(fetch_all(&[] as &[u8], |n| *n).is_empty());
    }

    #[test]
    fn sha256_hex_matches_a_known_digest() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn sha_pins() {
        let hash = sha256_hex(b"x");
        assert!(verify_sha("x", b"x", &[format!("x|{hash}")]).is_ok());
        assert!(verify_sha("x", b"y", &[format!("x|{hash}")]).is_err());
        // GitHub issue #211: an uppercase pin still matches.
        let upper = hash.to_ascii_uppercase();
        assert!(verify_sha("x", b"x", &[format!("x|{upper}")]).is_ok());
    }
}
