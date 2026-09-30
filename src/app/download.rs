use sha2::{Digest, Sha256};
use std::process::{Command, Stdio};

/// Arguments every `curl` download starts with: fail on HTTP errors, stay
/// quiet, follow redirects, and refuse anything but HTTPS (TLS 1.2+) on the
/// initial request and on every redirect hop. Every call site uses these so a
/// new download cannot miss the protocol restrictions.
pub(crate) const CURL_ARGS: [&str; 6] = [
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

/// Downloads a small text document (a release manifest or release metadata)
/// into memory; `what` names it in error messages.
pub(crate) fn fetch_text(url: &str, what: &str, headers: &[&str]) -> Result<String, String> {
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
    String::from_utf8(output.stdout).map_err(|_| format!("{what} is not valid UTF-8"))
}

pub(crate) fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.chars().all(|c| c.is_ascii_hexdigit())
}

pub fn verify_sha(label: &str, bytes: &[u8], pins: &[String]) -> Result<(), String> {
    let Some(expected) = pins.iter().find_map(|x| {
        x.split_once('|')
            .filter(|(l, _)| *l == label)
            .map(|(_, h)| h)
    }) else {
        return Ok(());
    };
    let actual = format!("{:x}", Sha256::digest(bytes));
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
        let joined = curl_shell_args();
        for flag in ["--proto =https", "--proto-redir =https", "--tlsv1.2"] {
            assert!(joined.contains(flag), "{joined}");
        }
        assert!(CURL_ARGS.iter().all(|a| {
            a.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-=.".contains(c))
        }));
    }

    #[test]
    fn sha_pins() {
        let hash = format!("{:x}", Sha256::digest(b"x"));
        assert!(verify_sha("x", b"x", &[format!("x|{hash}")]).is_ok());
        assert!(verify_sha("x", b"y", &[format!("x|{hash}")]).is_err());
        // GitHub issue #211: an uppercase pin still matches.
        let upper = hash.to_ascii_uppercase();
        assert!(verify_sha("x", b"x", &[format!("x|{upper}")]).is_ok());
    }
}
