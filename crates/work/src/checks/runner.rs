use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::bot_box::mark_names;
use super::config::{
    real_program, secret_env_name, writes_ok, ResolvedSet, BOT_CHECK, REPRO, REPRO_FETCH,
};
use super::pids::Pids;
use notchling_engine::delegate::build_target;

pub const OUTPUT_TAIL: usize = 64 * 1024;
pub const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";
const POLL: Duration = Duration::from_millis(20);
const SYSTEM_PATH: &str = "/usr/bin:/bin";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Pass,
    Fail,
    Timeout,
    Error,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepResult {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    pub verdict: Verdict,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    pub ms: u64,
    pub output: String,
    pub output_cut: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunResult {
    pub set: String,
    pub verdict: Verdict,
    pub ms: u64,
    pub sandboxed: bool,
    pub network: bool,
    pub steps: Vec<StepResult>,
}

#[derive(Debug, Clone)]
pub struct RunPlan {
    pub project: PathBuf,
    pub temp: PathBuf,
    pub home: Option<PathBuf>,
    pub sandbox: bool,
    pub deny: Vec<PathBuf>,
    pub build: Option<PathBuf>,
    own: Option<Pids>,
}

impl RunPlan {
    pub fn new(project: PathBuf, temp: PathBuf) -> RunPlan {
        RunPlan {
            project,
            temp,
            home: None,
            sandbox: true,
            deny: Vec::new(),
            build: None,
            own: None,
        }
    }

    pub fn in_own_folders(self, pids: Pids) -> RunPlan {
        let own = Some(pids);
        RunPlan { own, ..self }
    }
}

pub fn sandbox_available() -> bool {
    cfg!(target_os = "macos") && Path::new(SANDBOX_EXEC).exists()
}

pub const MACH_ALWAYS: &[&str] = &[
    "com.apple.system.opendirectoryd.libinfo",
    "com.apple.system.opendirectoryd.membership",
    "com.apple.system.DirectoryService.libinfo_v1",
    "com.apple.system.notification_center",
    "com.apple.system.logger",
    "com.apple.logd",
    "com.apple.diagnosticd",
    "com.apple.cfprefsd.daemon",
    "com.apple.cfprefsd.agent",
    "com.apple.FSEvents",
];

pub const MACH_NETWORK: &[&str] = &[
    "com.apple.dnssd.service",
    "com.apple.mDNSResponder",
    "com.apple.SystemConfiguration.configd",
    "com.apple.SystemConfiguration.DNSConfiguration",
    "com.apple.trustd",
    "com.apple.trustd.agent",
    "com.apple.networkd",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Net {
    Off,
    Loopback,
    On,
}

impl Net {
    pub fn of(set: &ResolvedSet) -> Net {
        if set.network {
            Net::On
        } else if set.loopback {
            Net::Loopback
        } else {
            Net::Off
        }
    }
}

pub const LOOPBACK: &str = "(allow network-outbound (remote ip \"localhost:*\"))\n(allow network-bind network-inbound (local ip \"localhost:*\"))\n";

pub fn profile(writes: usize, deny: usize, network: bool) -> String {
    net_profile(writes, deny, if network { Net::On } else { Net::Off })
}

pub fn net_profile(writes: usize, deny: usize, net: Net) -> String {
    let network = net == Net::On;
    let mut out = String::from(
        "(version 1)\n(allow default)\n(deny file-write*)\n(allow file-write*\n  (subpath (param \"PROJECT\"))\n  (subpath (param \"TEMP\"))\n  (literal \"/dev/null\")\n  (literal \"/dev/zero\")\n  (literal \"/dev/tty\")\n  (literal \"/dev/dtracehelper\")\n  (regex #\"^/dev/fd/\")",
    );
    for i in 0..writes {
        out.push_str(&format!("\n  (subpath (param \"W{i}\"))"));
    }
    out.push_str(")\n");
    out.push_str(
        "(deny file-write*\n  (subpath (param \"GIT\"))\n  (subpath (param \"NOTCHLING\")))\n",
    );
    for i in 0..deny {
        out.push_str(&format!(
            "(deny file-read* file-write* (subpath (param \"D{i}\")))\n"
        ));
    }
    out.push_str("(deny network* (remote unix-socket))\n(deny network* (local unix-socket))\n");
    if !network {
        out.push_str("(deny network*)\n");
    }
    if net == Net::Loopback {
        out.push_str(LOOPBACK);
    }
    out.push_str("(deny mach-lookup)\n(allow mach-lookup");
    let names = MACH_ALWAYS
        .iter()
        .chain(if network { MACH_NETWORK } else { &[] }.iter());
    for name in names {
        out.push_str(&format!("\n  (global-name \"{name}\")"));
    }
    out.push_str(")\n");
    out
}

fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

pub fn write_targets(
    set: &ResolvedSet,
    project: &Path,
    home: Option<&Path>,
) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    for w in &set.writes {
        if !writes_ok(w) {
            return Err(format!("writes can't name {w}"));
        }
        let (base, rel) = match w.strip_prefix("~/") {
            Some(rel) => (home.ok_or_else(|| format!("{w}: no home folder"))?, rel),
            None => (project, w.as_str()),
        };
        let base = std::fs::canonicalize(base).map_err(|e| format!("{w}: {e}"))?;
        let mut at = base.clone();
        for part in rel.split('/') {
            at.push(part);
            match std::fs::symlink_metadata(&at) {
                Ok(m) if m.file_type().is_symlink() => {
                    return Err(format!("{w} goes through a link"))
                }
                Ok(m) if m.is_dir() => {}
                Ok(_) => return Err(format!("{w} is not a folder")),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    std::fs::create_dir(&at).map_err(|e| format!("{w}: {e}"))?
                }
                Err(e) => return Err(format!("{w}: {e}")),
            }
        }
        let target = std::fs::canonicalize(&at).map_err(|e| format!("{w}: {e}"))?;
        if !target.starts_with(&base) || target == base {
            return Err(format!("{w} leaves its folder"));
        }
        out.push(target);
    }
    Ok(out)
}

const KEEPS_MARKS: &str = "\n(deny file-read-data file-write* (subpath (param \"UNMARKED\")))\n(deny file-write* (literal (param \"TEMP\")))\n";

fn is_repro(name: &str) -> bool {
    name == REPRO || name == REPRO_FETCH
}

fn repro_profile(cmd: &mut Command, env: &dyn Fn(&str) -> Option<String>, caches: bool) -> String {
    let mut profile = String::from(
        r#"(version 1)
(deny default)
(deny network*)
(allow process-exec process-fork)
(allow sysctl-read
    (sysctl-name "hw.ncpu" "hw.activecpu" "hw.availcpu" "hw.logicalcpu" "hw.logicalcpu_max"
        "hw.physicalcpu" "hw.physicalcpu_max" "hw.pagesize" "hw.pagesize32" "hw.memsize"
        "hw.cachelinesize" "hw.l1dcachesize" "hw.l2cachesize" "hw.l3cachesize"
        "hw.cputype" "hw.cpusubtype" "hw.cpu64bit_capable" "hw.machine" "hw.model" "hw.byteorder"
        "hw.packages" "kern.osrelease" "kern.ostype" "kern.osversion" "kern.osproductversion"
        "kern.version" "kern.argmax" "kern.maxfilesperproc" "sysctl.proc_translated")
    (sysctl-name-prefix "hw.optional."))
(allow file-read* (subpath (param "PROJECT")) (subpath (param "TEMP"))
    (subpath "/bin") (subpath "/usr/bin") (subpath "/usr/lib") (subpath "/usr/libexec")
    (subpath "/usr/share") (subpath "/System/Library") (subpath "/Library/Developer/CommandLineTools")
    (subpath "/Applications/Xcode.app/Contents/Developer") (literal "/dev/urandom") (literal "/dev/random"))
(allow file-write* (subpath (param "TEMP")))
(allow file-read* file-write* (literal "/dev/null"))
"#,
    );
    if let Some(home) = env("HOME") {
        let mut readable = vec![".cargo/bin", ".rustup/toolchains", ".rustup/settings.toml"];
        if caches {
            readable.extend([".cargo/registry", ".cargo/git"]);
        }
        for (i, rel) in readable.iter().enumerate() {
            let path = Path::new(&home).join(rel);
            if path.is_absolute() && path.canonicalize().is_ok_and(|real| real == path) {
                cmd.arg("-D").arg(format!("R{i}={}", path.display()));
                profile.push_str(&format!("(allow file-read* (subpath (param \"R{i}\")))\n"));
            }
        }
    }
    profile
}

fn passed(set: &ResolvedSet, env: &dyn Fn(&str) -> Option<String>, name: &str) -> Option<String> {
    if secret_env_name(name) || !set.env_pass.iter().any(|n| n == name) {
        return None;
    }
    env(name).filter(|v| !v.is_empty())
}

fn configured_target(cargo_home: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(cargo_home.join("config.toml")).ok()?;
    let table: toml::Table = text.parse().ok()?;
    let dir = table.get("build")?.get("target-dir")?.as_str()?;
    Some(cargo_home.parent()?.join(dir))
}

const GUARDED_IN_HOME: [&str; 12] = [
    ".cargo",
    ".rustup",
    ".local",
    ".ssh",
    ".gnupg",
    ".claude",
    ".codex",
    ".gemini",
    ".config",
    ".notchling",
    "Library",
    ".aws",
];

fn guarded_in_home(home: &Path, target: &Path) -> bool {
    if target.starts_with(home.join("Library/Caches")) && target != home.join("Library/Caches") {
        return false;
    }
    GUARDED_IN_HOME.iter().any(|inner| {
        let guarded = home.join(inner);
        guarded.starts_with(target) || target.starts_with(&guarded)
    })
}

fn runs_cargo(argv: &[String]) -> bool {
    real_program(argv)
        .ok()
        .and_then(|at| argv.get(at))
        .is_some_and(|program| program == "cargo")
}

fn runs_go(argv: &[String]) -> bool {
    real_program(argv)
        .ok()
        .and_then(|at| argv.get(at))
        .is_some_and(|program| program == "go")
}

fn job_target(
    set: &ResolvedSet,
    plan: &RunPlan,
    project: &Path,
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<PathBuf> {
    let chosen = ["CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR"]
        .iter()
        .any(|name| passed(set, env, name).is_some());
    if chosen {
        return None;
    }
    usable_target(
        plan.build.as_deref()?,
        project,
        home_of(plan, env).as_deref(),
    )
}

pub fn cargo_target(
    set: &ResolvedSet,
    argv: &[String],
    project: &Path,
    home: Option<&Path>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<PathBuf> {
    usable_target(
        &wanted_target(set, argv, project, home, env)?,
        project,
        home,
    )
}

fn wanted_target(
    set: &ResolvedSet,
    argv: &[String],
    project: &Path,
    home: Option<&Path>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<PathBuf> {
    if !runs_cargo(argv) {
        return None;
    }
    let wanted = match passed(set, env, "CARGO_TARGET_DIR")
        .or_else(|| passed(set, env, "CARGO_BUILD_TARGET_DIR"))
    {
        Some(dir) => project.join(dir),
        None => {
            let cargo_home = match passed(set, env, "CARGO_HOME") {
                Some(dir) => PathBuf::from(dir),
                None if set.env_pass.iter().any(|k| k == "HOME") => home?.join(".cargo"),
                None => return None,
            };
            configured_target(&cargo_home)?
        }
    };
    Some(wanted)
}

fn usable_target(wanted: &Path, project: &Path, home: Option<&Path>) -> Option<PathBuf> {
    let target = std::fs::canonicalize(wanted).ok()?;
    if target != wanted || !target.is_dir() || guarded(&target, project, home) {
        return None;
    }
    Some(target)
}

fn guarded(target: &Path, project: &Path, home: Option<&Path>) -> bool {
    target.parent().is_none()
        || home.is_some_and(|h| h.starts_with(target) || guarded_in_home(h, target))
        || [".git", ".notchling"].iter().any(|inner| {
            let kept = project.join(inner);
            kept.starts_with(target) || target.starts_with(&kept)
        })
}

fn missing_target(wanted: &Path, project: &Path, home: Option<&Path>) -> bool {
    let Some(there) = wanted.ancestors().find(|at| at.symlink_metadata().is_ok()) else {
        return false;
    };
    let Ok(rest) = wanted.strip_prefix(there) else {
        return false;
    };
    let plain = rest
        .components()
        .all(|part| matches!(part, Component::Normal(_)));
    wanted.is_absolute()
        && there != wanted
        && plain
        && std::fs::canonicalize(there)
            .is_ok_and(|real| real == there && !guarded(&real.join(rest), project, home))
}

fn make_missing_target(
    set: &ResolvedSet,
    argv: &[String],
    plan: &RunPlan,
    env: &dyn Fn(&str) -> Option<String>,
) -> bool {
    if !plan.sandbox || is_repro(&set.name) {
        return false;
    }
    let project = real(&plan.project);
    let home = home_of(plan, env);
    wanted_target(set, argv, &project, home.as_deref(), env).is_some_and(|wanted| {
        missing_target(&wanted, &project, home.as_deref()) && build_target::create(&wanted).is_ok()
    })
}

fn home_of(plan: &RunPlan, env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let home = env("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .or_else(|| plan.home.clone())?;
    std::fs::canonicalize(home).ok()
}

fn quoted_or_bare(value: &str) -> Option<String> {
    let value = value.trim();
    let name = match value.find(['"', '\'']) {
        Some(open) => {
            let quote = value[open..].chars().next()?;
            let rest = &value[open + 1..];
            &rest[..rest.find(quote)?]
        }
        None => value.split(['#', ' ', '\t']).next()?,
    };
    (!name.is_empty()).then(|| name.to_string())
}

fn toolchain_name(env: &dyn Fn(&str) -> Option<String>, project: &Path) -> Option<String> {
    if let Some(name) = env("RUSTUP_TOOLCHAIN").filter(|n| !n.is_empty()) {
        return Some(name);
    }
    if let Ok(text) = std::fs::read_to_string(project.join("rust-toolchain.toml")) {
        return text.lines().find_map(|line| {
            let (key, value) = line.split_once('=')?;
            if key.trim() != "channel" {
                return None;
            }
            quoted_or_bare(value)
        });
    }
    let plain = std::fs::read_to_string(project.join("rust-toolchain")).ok()?;
    let name = plain.lines().next()?.trim();
    (!name.is_empty() && !name.contains('=')).then(|| name.to_string())
}

fn host_triple() -> Option<String> {
    let arch = match std::env::consts::ARCH {
        arch @ ("aarch64" | "x86_64") => arch,
        _ => return None,
    };
    let rest = match std::env::consts::OS {
        "macos" => "apple-darwin",
        "linux" => "unknown-linux-gnu",
        "windows" => "pc-windows-msvc",
        _ => return None,
    };
    Some(format!("{arch}-{rest}"))
}

fn toolchain_bin(rustup_home: &Path, name: &str) -> Option<PathBuf> {
    let toolchains = rustup_home.join("toolchains");
    let with_host = host_triple().map(|host| format!("{name}-{host}"));
    [with_host, Some(name.to_string())]
        .into_iter()
        .flatten()
        .map(|dir| toolchains.join(dir).join("bin"))
        .find(|bin| bin.is_dir())
}

fn absolute_env(env: &dyn Fn(&str) -> Option<String>, name: &str) -> Option<PathBuf> {
    env(name).map(PathBuf::from).filter(|p| p.is_absolute())
}

pub fn tool_path(
    env: &dyn Fn(&str) -> Option<String>,
    home: Option<&Path>,
    project: &Path,
) -> String {
    let mut dirs: Vec<String> = Vec::new();
    let mut add = |dir: String| {
        if Path::new(&dir).is_absolute() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    };
    for dir in env("PATH").unwrap_or_default().split(':') {
        add(dir.to_string());
    }
    let cargo_home = absolute_env(env, "CARGO_HOME").or_else(|| home.map(|h| h.join(".cargo")));
    if let Some(cargo_home) = cargo_home {
        add(cargo_home.join("bin").display().to_string());
    }
    let rustup_home = absolute_env(env, "RUSTUP_HOME").or_else(|| home.map(|h| h.join(".rustup")));
    if let (Some(rustup_home), Some(name)) = (rustup_home, toolchain_name(env, project)) {
        if let Some(bin) = toolchain_bin(&rustup_home, &name) {
            add(bin.display().to_string());
        }
    }
    for dir in SYSTEM_PATH.split(':') {
        add(dir.to_string());
    }
    dirs.join(":")
}

fn runnable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

enum Missing {
    NotOnPath(String),
    NotThere(String),
}

fn missing_program(argv: &[String], path: &str, project: &Path) -> Option<Missing> {
    let program = argv.get(real_program(argv).ok()?)?;
    if program.contains('/') {
        return (!runnable(&project.join(program))).then(|| Missing::NotThere(program.clone()));
    }
    let found = path
        .split(':')
        .filter(|dir| Path::new(dir).is_absolute())
        .any(|dir| runnable(&Path::new(dir).join(program)));
    (!found).then(|| Missing::NotOnPath(program.clone()))
}

fn path_of(cmd: &Command) -> String {
    cmd.get_envs()
        .find(|(key, _)| *key == "PATH")
        .and_then(|(_, value)| value)
        .and_then(|value| value.to_str())
        .unwrap_or(SYSTEM_PATH)
        .to_string()
}

pub fn command(
    set: &ResolvedSet,
    argv: &[String],
    plan: &RunPlan,
    writes: &[PathBuf],
    env: &dyn Fn(&str) -> Option<String>,
) -> Command {
    let project = real(&plan.project);
    let temp = real(&plan.temp);
    let shared = if is_repro(&set.name) {
        None
    } else {
        cargo_target(set, argv, &project, home_of(plan, env).as_deref(), env)
    };
    let own = shared
        .as_ref()
        .and_then(|_| job_target(set, plan, &project, env));
    let cargo = own.clone().or(shared).filter(|_| plan.sandbox);
    let writes: Vec<PathBuf> = writes.iter().cloned().chain(cargo).collect();
    let mut cmd = if plan.sandbox {
        let mut cmd = Command::new(SANDBOX_EXEC);
        cmd.arg("-D")
            .arg(format!("PROJECT={}", project.display()))
            .arg("-D")
            .arg(format!("TEMP={}", temp.display()))
            .arg("-D")
            .arg(format!(
                "UNMARKED={}",
                temp.join(&mark_names().refused).display()
            ))
            .arg("-D")
            .arg(format!("GIT={}", project.join(".git").display()))
            .arg("-D")
            .arg(format!(
                "NOTCHLING={}",
                project.join(".notchling").display()
            ));
        for (i, w) in writes.iter().enumerate() {
            cmd.arg("-D").arg(format!("W{i}={}", w.display()));
        }
        for (i, d) in plan.deny.iter().enumerate() {
            cmd.arg("-D").arg(format!("D{i}={}", real(d).display()));
        }
        let policy = if is_repro(&set.name) {
            repro_profile(&mut cmd, env, set.name == REPRO_FETCH)
        } else {
            net_profile(writes.len(), plan.deny.len(), Net::of(set))
        };
        cmd.arg("-p").arg(policy + KEEPS_MARKS);
        cmd.args(argv);
        cmd
    } else {
        let mut cmd = Command::new(&argv[0]);
        cmd.args(&argv[1..]);
        cmd
    };
    cmd.env_clear();
    for name in &set.env_pass {
        if secret_env_name(name) {
            continue;
        }
        if let Some(value) = env(name) {
            cmd.env(name, value);
        }
    }
    if is_repro(&set.name) {
        cmd.env("HOME", &temp)
            .env("CARGO_HOME", temp.join(".cargo"))
            .env("CARGO_TARGET_DIR", temp.join("target"));
        if let Some(home) = env("HOME") {
            cmd.env("RUSTUP_HOME", Path::new(&home).join(".rustup"));
            cmd.env("PATH", format!("{home}/.cargo/bin:/usr/bin:/bin"));
        }
    }
    if !is_repro(&set.name) {
        cmd.env(
            "PATH",
            tool_path(env, home_of(plan, env).as_deref(), &project),
        );
        if runs_cargo(argv) && passed(set, env, "CARGO_INCREMENTAL").is_none() {
            cmd.env("CARGO_INCREMENTAL", "0");
        }
        if runs_go(argv) && plan.sandbox && passed(set, env, "GOCACHE").is_none() {
            cmd.env("GOCACHE", temp.join("go-cache"));
        }
        if let Some(own) = own {
            cmd.env("CARGO_TARGET_DIR", own);
        }
    }
    cmd.env("TMPDIR", &temp);
    cmd.current_dir(&project);
    cmd.stdin(Stdio::null());
    cmd
}

fn tail(file: &mut std::fs::File) -> (String, bool) {
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let cut = len > OUTPUT_TAIL as u64;
    let start = len.saturating_sub(OUTPUT_TAIL as u64);
    let mut buf = Vec::new();
    if file.seek(SeekFrom::Start(start)).is_ok() {
        let _ = file.take(OUTPUT_TAIL as u64).read_to_end(&mut buf);
    }
    (String::from_utf8_lossy(&buf).into_owned(), cut)
}

#[cfg(unix)]
fn kill_group(pid: u32) {
    unsafe {
        libc::kill(-(pid as i32), libc::SIGKILL);
    }
}

#[cfg(unix)]
const FILE_LIMIT: u64 = 4 << 30;
#[cfg(unix)]
const REPRO_OPEN_FILES: u64 = 1024;
#[cfg(unix)]
const BOT_OPEN_FILES: u64 = 4096;
#[cfg(unix)]
const SCAN_EVERY: Duration = Duration::from_millis(200);

#[cfg(not(unix))]
fn kill_group(_pid: u32) {}

pub fn run_step(
    set: &ResolvedSet,
    index: usize,
    plan: &RunPlan,
    writes: &[PathBuf],
    limit: Duration,
    env: &dyn Fn(&str) -> Option<String>,
) -> StepResult {
    run_step_until(set, index, plan, writes, limit, env, &|| false)
}

pub fn run_step_until(
    set: &ResolvedSet,
    index: usize,
    plan: &RunPlan,
    writes: &[PathBuf],
    limit: Duration,
    env: &dyn Fn(&str) -> Option<String>,
    stop: &dyn Fn() -> bool,
) -> StepResult {
    let step = &set.steps[index];
    let started = Instant::now();
    let done = |verdict, exit, output: String, cut| StepResult {
        id: step.id.clone(),
        layer: step.layer.clone(),
        verdict,
        exit,
        ms: started.elapsed().as_millis() as u64,
        output,
        output_cut: cut,
    };
    let Ok(id) = notchling_engine::bridge::net::crypto::uuid_v4() else {
        return done(Verdict::Error, None, String::new(), false);
    };
    let path = plan.temp.join(format!("step-{id}.log"));
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let Ok(mut log) = options.open(&path) else {
        return done(Verdict::Error, None, "no output file".to_string(), false);
    };
    if std::fs::remove_file(&path).is_err() {
        return done(Verdict::Error, None, String::new(), false);
    }
    let (Ok(out), Ok(err)) = (log.try_clone(), log.try_clone()) else {
        return done(Verdict::Error, None, String::new(), false);
    };
    let mut cmd = command(set, &step.run, plan, writes, env);
    match missing_program(&step.run, &path_of(&cmd), &plan.project) {
        Some(Missing::NotOnPath(program)) => {
            let why = notchling_locale::inbox::checks_gate_not_on_path(&program);
            return done(
                Verdict::Error,
                None,
                notchling_locale::inbox::checks_gate_spawn_failed(&why),
                false,
            );
        }
        Some(Missing::NotThere(program)) => {
            return done(
                Verdict::Fail,
                None,
                notchling_locale::inbox::checks_gate_program_gone(&program),
                false,
            );
        }
        None => {}
    }
    if make_missing_target(set, &step.run, plan, env) {
        cmd = command(set, &step.run, plan, writes, env);
    }
    cmd.stdout(Stdio::from(out)).stderr(Stdio::from(err));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
        let limits = if is_repro(&set.name) {
            vec![
                (libc::RLIMIT_CPU, limit.as_secs().saturating_add(5)),
                (libc::RLIMIT_FSIZE, FILE_LIMIT),
                (libc::RLIMIT_NOFILE, REPRO_OPEN_FILES),
            ]
        } else if set.name == BOT_CHECK {
            vec![
                (libc::RLIMIT_FSIZE, FILE_LIMIT),
                (libc::RLIMIT_NOFILE, BOT_OPEN_FILES),
            ]
        } else {
            Vec::new()
        };
        if !limits.is_empty() {
            unsafe {
                cmd.pre_exec(move || {
                    for &(resource, value) in &limits {
                        let mut now = libc::rlimit {
                            rlim_cur: 0,
                            rlim_max: 0,
                        };
                        if libc::getrlimit(resource, &mut now) != 0 {
                            return Err(std::io::Error::last_os_error());
                        }
                        let cap = (value as libc::rlim_t).min(now.rlim_max);
                        let lowered = libc::rlimit {
                            rlim_cur: cap,
                            rlim_max: cap,
                        };
                        if libc::setrlimit(resource, &lowered) != 0 {
                            return Err(std::io::Error::last_os_error());
                        }
                    }
                    Ok(())
                });
            }
        }
    }
    let refused = plan.temp.join(&mark_names().refused);
    if plan.own.is_some() && plan.sandbox && std::fs::create_dir_all(refused).is_err() {
        return done(Verdict::Error, None, String::new(), false);
    }
    #[cfg(unix)]
    let since = super::procs::now();
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let verdict = if plan.sandbox {
                Verdict::Error
            } else {
                Verdict::Fail
            };
            return done(
                verdict,
                None,
                notchling_locale::inbox::checks_gate_spawn_failed(&e.to_string()),
                false,
            );
        }
    };
    let pid = child.id();
    #[cfg(unix)]
    let mut seen = super::procs::Tracker::default();
    #[cfg(unix)]
    let mut scanned = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() >= limit || stop() => {
                #[cfg(unix)]
                if let Some(pids) = &plan.own {
                    seen.scan(pid, pids);
                    seen.kill();
                }
                kill_group(pid);
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => {
                #[cfg(unix)]
                if let Some(pids) = plan
                    .own
                    .as_ref()
                    .filter(|_| scanned.elapsed() >= SCAN_EVERY)
                {
                    seen.scan(pid, pids);
                    scanned = Instant::now();
                }
                std::thread::sleep(POLL)
            }
            Err(_) => {
                kill_group(pid);
                let _ = child.wait();
                break None;
            }
        }
    };
    if status.is_some() {
        kill_group(pid);
    }
    #[cfg(unix)]
    if let Some(pids) = &plan.own {
        seen.kill();
        super::procs::sweep_orphans(
            since,
            &[plan.temp.as_path(), plan.project.as_path()],
            plan.temp.as_path(),
            pids,
        );
    }
    let (output, cut) = tail(&mut log);
    match status {
        None => done(Verdict::Timeout, None, output, cut),
        Some(s) if s.success() => done(Verdict::Pass, Some(0), output, cut),
        Some(s) => done(Verdict::Fail, s.code(), output, cut),
    }
}

pub fn run_set(
    set: &ResolvedSet,
    plan: &RunPlan,
    env: &dyn Fn(&str) -> Option<String>,
    still_approved: &dyn Fn() -> Result<(), String>,
) -> RunResult {
    run_set_until(set, plan, env, still_approved, &|| false)
}

pub fn run_set_until(
    set: &ResolvedSet,
    plan: &RunPlan,
    env: &dyn Fn(&str) -> Option<String>,
    still_approved: &dyn Fn() -> Result<(), String>,
    cancel: &dyn Fn() -> bool,
) -> RunResult {
    let started = Instant::now();
    let budget = Duration::from_secs(set.budget_seconds);
    let mut steps = Vec::new();
    let mut stop = false;
    let mut refusal = None;
    let writes = if plan.sandbox {
        match write_targets(set, &real(&plan.project), plan.home.as_deref()) {
            Ok(w) => w,
            Err(e) => {
                refusal = Some(e);
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };
    for (i, step) in set.steps.iter().enumerate() {
        if !stop && refusal.is_none() {
            if let Err(why) = still_approved() {
                refusal = Some(why);
            }
        }
        if let Some(why) = refusal.take() {
            stop = true;
            steps.push(StepResult {
                id: step.id.clone(),
                layer: step.layer.clone(),
                verdict: Verdict::Error,
                exit: None,
                ms: 0,
                output: why,
                output_cut: false,
            });
            continue;
        }
        let left = budget.saturating_sub(started.elapsed());
        if stop || left.is_zero() || cancel() {
            stop = true;
            steps.push(StepResult {
                id: step.id.clone(),
                layer: step.layer.clone(),
                verdict: Verdict::Skipped,
                exit: None,
                ms: 0,
                output: String::new(),
                output_cut: false,
            });
            continue;
        }
        let limit = step
            .timeout_seconds
            .map(Duration::from_secs)
            .map_or(left, |t| t.min(left));
        let result = run_step_until(set, i, plan, &writes, limit, env, cancel);
        if result.verdict == Verdict::Timeout {
            stop = true;
        }
        steps.push(result);
    }
    let verdict = overall(&steps);
    RunResult {
        set: set.name.clone(),
        verdict,
        ms: started.elapsed().as_millis() as u64,
        sandboxed: plan.sandbox,
        network: set.network,
        steps,
    }
}

pub fn overall(steps: &[StepResult]) -> Verdict {
    let any = |v: Verdict| steps.iter().any(|s| s.verdict == v);
    if any(Verdict::Error) {
        Verdict::Error
    } else if any(Verdict::Fail) {
        Verdict::Fail
    } else if any(Verdict::Timeout) {
        Verdict::Timeout
    } else if steps.iter().all(|s| s.verdict == Verdict::Skipped) && !steps.is_empty() {
        Verdict::Skipped
    } else {
        Verdict::Pass
    }
}

#[cfg(test)]
#[path = "runner_tests.rs"]
mod runner_tests;

#[cfg(test)]
#[path = "sandbox_tests.rs"]
mod sandbox_tests;
