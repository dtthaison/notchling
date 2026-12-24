use crate::permission::Mode;
use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) const SEATBELT: &str = "/usr/bin/sandbox-exec";
pub(crate) const FULL_REQUIRES_SANDBOX: &str =
    "Full mode needs a working sandbox. To run without one, pass --no-sandbox in a terminal.";
pub(crate) const NO_SANDBOX: &str = "Commands run without a sandbox and require approval.";

pub(crate) struct Policy {
    pub cwd: PathBuf,
    pub writable: Vec<PathBuf>,
    pub protected: Vec<PathBuf>,
    pub denied: Vec<PathBuf>,
    pub socket: Option<PathBuf>,
    pub network: bool,
    pub read_only: bool,
}

pub(crate) fn quoted(path: &Path) -> Result<String, String> {
    let value = path
        .to_str()
        .filter(|s| !s.chars().any(char::is_control))
        .ok_or("A sandbox path contains unsupported characters.")?;
    Ok(format!(
        "\"{}\"",
        value.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}

pub(crate) fn profile(policy: &Policy) -> Result<String, String> {
    let mut text = String::from(
        "(version 1)\n(deny default)\n(allow file-read* process-exec process-fork user-preference-read)\n(allow process-info* signal (target same-sandbox))\n(allow sysctl-read (sysctl-name-prefix \"hw.\") (sysctl-name-prefix \"machdep.cpu.\") (sysctl-name \"kern.argmax\" \"kern.hostname\" \"kern.osproductversion\" \"kern.osrelease\" \"kern.ostype\" \"kern.osversion\" \"kern.version\" \"vm.loadavg\"))\n(allow file-write-data (require-all (literal \"/dev/null\") (vnode-type CHARACTER-DEVICE)))\n",
    );
    let writable: BTreeSet<_> = std::iter::once(&policy.cwd)
        .chain(&policy.writable)
        .collect();
    if !policy.read_only {
        for root in &writable {
            let _ = writeln!(text, "(allow file-write* (subpath {}))", quoted(root)?);
        }
    }
    if policy.network {
        text.push_str("(allow system-socket (socket-domain AF_INET) (socket-domain AF_INET6))\n(allow network-bind network-inbound (local ip \"*:*\"))\n(allow network-outbound (remote ip \"*:*\"))\n(allow mach-lookup (global-name \"com.apple.mDNSResponder\") (global-name \"com.apple.TrustEvaluationAgent\"))\n");
    }
    for path in &policy.protected {
        let _ = writeln!(text, "(deny file-write* (subpath {}))", quoted(path)?);
    }
    for path in &policy.denied {
        let _ = writeln!(
            text,
            "(deny file-read* file-write* (subpath {}))",
            quoted(path)?
        );
    }
    if !policy.read_only {
        let anchors: BTreeSet<_> = policy
            .protected
            .iter()
            .chain(&policy.denied)
            .flat_map(|path| path.ancestors().skip(1))
            .chain(writable.iter().copied().map(PathBuf::as_path))
            .filter(|path| writable.iter().any(|root| path.starts_with(root)))
            .collect();
        for path in anchors {
            let _ = writeln!(text, "(deny file-write-unlink (literal {}))", quoted(path)?);
        }
    }
    text.push_str("(deny system-fcntl (fcntl-command 80 110))\n");
    if let Some(socket) = &policy.socket {
        let path = quoted(socket)?;
        let _ = writeln!(text, "(allow file-read-metadata (literal {path}))");
        let _ = writeln!(text, "(allow process-info-pidinfo)");
        let _ = writeln!(text, "(allow system-socket (socket-domain AF_UNIX))");
        let _ = writeln!(
            text,
            "(allow network-outbound (remote unix-socket (literal {path})))"
        );
    }
    Ok(text)
}

pub(crate) fn available() -> bool {
    cfg!(target_os = "macos") && Path::new(SEATBELT).is_file()
}

pub(crate) fn shell(profile: Option<&str>, command: &str) -> Command {
    let mut child = match profile {
        Some(p) => {
            let mut cmd = Command::new(SEATBELT);
            cmd.args(["-p", p, "/bin/sh"]);
            cmd
        }
        None => Command::new("/bin/sh"),
    };
    child.args(["-c", command]);
    child
}

pub(crate) fn full_allowed(mode: Mode, working: bool, disabled: bool, terminal: bool) -> bool {
    mode.bounds() != Mode::Full || if disabled { terminal } else { working }
}

pub(crate) fn denial(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("operation not permitted")
        || lower
            .split(|c: char| !c.is_ascii_alphabetic())
            .any(|word| word == "deny")
}

#[cfg(test)]
#[path = "sandbox_tests.rs"]
mod tests;
