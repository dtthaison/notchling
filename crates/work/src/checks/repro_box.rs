use std::path::Path;
use std::process::{Command, ExitStatus};

use super::runner::{StepResult, Verdict};

const LINKERS: [(&str, &str); 2] = [
    (
        "/Library/Developer/CommandLineTools/usr/bin",
        "/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk",
    ),
    (
        "/Applications/Xcode.app/Contents/Developer/Toolchains/XcodeDefault.xctoolchain/usr/bin",
        "/Applications/Xcode.app/Contents/Developer/Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk",
    ),
];

pub(super) fn repro_profile(
    cmd: &mut Command,
    env: &dyn Fn(&str) -> Option<String>,
    caches: bool,
) -> String {
    let mut profile = String::from(
        r#"(version 1)
(deny default)
(deny network*)
(allow process-exec process-fork)
(allow sysctl-read
    (sysctl-name "hw.ncpu" "hw.activecpu" "hw.availcpu" "hw.logicalcpu" "hw.logicalcpu_max"
        "hw.physicalcpu" "hw.physicalcpu_max" "hw.pagesize" "hw.pagesize32" "hw.pagesize_compat" "hw.memsize"
        "hw.cachelinesize" "hw.l1dcachesize" "hw.l2cachesize" "hw.l3cachesize"
        "hw.cputype" "hw.cpusubtype" "hw.cpu64bit_capable" "hw.machine" "hw.model" "hw.byteorder"
        "hw.packages" "kern.osrelease" "kern.ostype" "kern.osversion" "kern.osproductversion"
        "kern.version" "kern.argmax" "kern.maxfilesperproc" "sysctl.proc_translated")
    (sysctl-name-prefix "hw.optional."))
(allow file-read* (subpath (param "PROJECT")) (subpath (param "TEMP"))
    (subpath "/bin") (subpath "/usr/bin") (subpath "/usr/lib") (subpath "/usr/libexec")
    (subpath "/usr/share") (subpath "/System/Library") (subpath "/Library/Developer/CommandLineTools")
    (subpath "/Applications/Xcode.app/Contents/Developer") (literal "/dev/urandom") (literal "/dev/random")
    (literal "/private/etc/ssl/openssl.cnf") (literal "/private/var/select/sh"))
(allow file-read-data (literal "/"))
(allow file-read-metadata (path-ancestors (param "PROJECT")) (path-ancestors (param "TEMP")))
(allow file-write* (subpath (param "TEMP")))
(allow file-read* file-write* (literal "/dev/null"))
"#,
    );
    if let Some(home) = env("HOME") {
        let mut readable = vec![".cargo/bin", ".rustup/toolchains", ".rustup/settings.toml"];
        if caches {
            readable.extend([".cargo/registry", ".cargo/git"]);
        }
        let seen = [".rustup", ".rustup/update-hashes"];
        for (i, rel) in readable.iter().chain(&seen).enumerate() {
            let path = Path::new(&home).join(rel);
            if path.is_absolute() && path.canonicalize().is_ok_and(|real| real == path) {
                let rule = if seen.contains(rel) {
                    "file-read-metadata (literal"
                } else {
                    "file-read* (subpath"
                };
                cmd.arg("-D").arg(format!("R{i}={}", path.display()));
                profile.push_str(&format!("(allow {rule} (param \"R{i}\")))\n"));
            }
        }
    }
    profile
}

pub(super) fn find_tools(cmd: &mut Command, home: Option<&str>) {
    let linker = LINKERS
        .iter()
        .find(|(bin, sdk)| Path::new(bin).join("cc").is_file() && Path::new(sdk).is_dir());
    if let Some((_, sdk)) = linker {
        cmd.env("SDKROOT", sdk);
    }
    if let Some(home) = home {
        let linker = linker.map_or(String::new(), |(bin, _)| format!("{bin}:"));
        cmd.env("RUSTUP_HOME", Path::new(home).join(".rustup"));
        cmd.env("PATH", format!("{home}/.cargo/bin:{linker}/usr/bin:/bin"));
    }
}

#[cfg(unix)]
pub(super) fn ended_at_start(status: &ExitStatus, output: &str) -> bool {
    use std::os::unix::process::ExitStatusExt;
    status.signal() == Some(libc::SIGABRT) && output.trim().is_empty()
}

#[cfg(not(unix))]
pub(super) fn ended_at_start(_status: &ExitStatus, _output: &str) -> bool {
    false
}

pub fn refusal_text() -> &'static str {
    notchling_locale::inbox::checks_gate_sandbox_refused()
}

pub fn sandbox_refused(step: &StepResult) -> bool {
    step.verdict == Verdict::Error && step.output == refusal_text()
}
