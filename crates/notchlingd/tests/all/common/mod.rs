#![allow(dead_code)]

pub mod audit;
pub mod model;
pub mod tether;
pub mod verified;

use notchling_local_api::{Client, ClientKind};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tether::Tethered;

pub struct Dir(pub PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub trait SpawnRetrying {
    fn spawn_retrying(&mut self) -> Child;
    fn spawn_daemon(&mut self) -> Tethered;
}

impl SpawnRetrying for Command {
    fn spawn_retrying(&mut self) -> Child {
        spawn_retrying(self)
    }

    fn spawn_daemon(&mut self) -> Tethered {
        Tethered::spawn(self)
    }
}

pub fn spawn_retrying(command: &mut Command) -> Child {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match command.spawn() {
            Err(e)
                if e.kind() == std::io::ErrorKind::ExecutableFileBusy
                    && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            other => return other.unwrap(),
        }
    }
}

pub fn scratch(tag: &str) -> Dir {
    let dir =
        notchling_platform::files::short_temp().join(format!("nl-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Dir(dir)
}

pub fn fake_daemon() -> PathBuf {
    static MADE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    MADE.get_or_init(|| {
        let me = std::env::current_exe().unwrap();
        let built = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("fake-daemon")
            .join(me.file_name().unwrap());
        let binary = built.join("debug").join("notchling");
        std::fs::create_dir_all(built.join("debug")).unwrap();
        std::fs::write(built.join("CACHEDIR.TAG"), "").unwrap();
        let made = |path: &Path| {
            let meta = path.metadata().ok()?;
            Some((meta.len(), meta.modified().ok()?))
        };
        let (size, changed) = made(&me).unwrap();
        if made(&binary).is_none_or(|(had, at)| had != size || at < changed) {
            let new = built.join(format!("new-{}", std::process::id()));
            std::fs::copy(&me, &new).unwrap();
            std::fs::File::options()
                .append(true)
                .open(&new)
                .and_then(|file| file.set_modified(std::time::SystemTime::now()))
                .unwrap();
            std::fs::rename(&new, &binary).unwrap();
        }
        binary
    })
    .clone()
}

pub fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

pub fn fixture_root(dir: &Path) -> PathBuf {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../app/fixtures/notch");
    let root = dir.join("root");
    copy_tree(&fixture, &root);
    root
}

pub fn home(dir: &Path) -> PathBuf {
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    home
}

pub fn socket(root: &Path) -> PathBuf {
    root.join("notchling/notchlingd.sock")
}

fn warm_up(socket: &Path) {
    let deadline = Instant::now() + Duration::from_secs(120);
    while Instant::now() < deadline {
        if let Ok(mut client) = Client::connect(socket, ClientKind::Cli, "0.1.0") {
            client.set_timeout(Duration::from_secs(120));
            if client.call("versions.get", serde_json::json!({})).is_ok() {
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

pub struct Daemon {
    child: Option<Tethered>,
}

fn alive(pid: libc::pid_t) -> bool {
    unsafe { libc::kill(pid, 0) == 0 }
}

fn children(pid: u32) -> Vec<u32> {
    let listed = Command::new("pgrep")
        .args(["-P", &pid.to_string()])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let Ok(listed) = listed else {
        return Vec::new();
    };
    String::from_utf8_lossy(&listed.stdout)
        .lines()
        .filter_map(|line| line.trim().parse().ok())
        .collect()
}

pub fn kill_tree(pid: u32) {
    if pid <= 1 {
        return;
    }
    let mut all = vec![pid];
    let mut at = 0;
    while at < all.len() && all.len() < 256 {
        unsafe { libc::kill(all[at] as libc::pid_t, libc::SIGSTOP) };
        for child in children(all[at]) {
            if child > 1 && !all.contains(&child) {
                all.push(child);
            }
        }
        at += 1;
    }
    for pid in all {
        unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
    }
}

impl Daemon {
    pub fn start(root: &Path, home: &Path) -> Daemon {
        Daemon::spawn(root, home, false, &[])
    }

    pub fn start_for_app(root: &Path, home: &Path) -> Daemon {
        Daemon::spawn(root, home, true, &[])
    }

    pub fn start_for_phone(root: &Path, home: &Path) -> Daemon {
        Daemon::spawn(root, home, true, &[("NOTCHLING_BRIDGE_PORTS", "any")])
    }

    fn spawn(root: &Path, home: &Path, app: bool, extra: &[(&str, &str)]) -> Daemon {
        let mut command = Command::new(env!("CARGO_BIN_EXE_notchling"));
        command
            .arg("daemon")
            .env_remove("NOTCHLING_BRIDGE_PORTS")
            .envs(extra.iter().copied())
            .env("NOTCHLING_DISK_WATCH", "off")
            .env("NOTCHLING_DATA_ROOT", root)
            .env("HOME", home)
            .env(BRAIN_ENV, fake_brain(root))
            .env_remove(notchling_local_api::APP_TIER_PATHS_ENV);
        if app {
            command.env(
                notchling_local_api::APP_TIER_PATHS_ENV,
                std::env::current_exe().unwrap(),
            );
        }
        let child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn_daemon();
        let socket = socket(root);
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if std::os::unix::net::UnixStream::connect(&socket).is_ok() {
                return Daemon { child: Some(child) };
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let mut child = child;
        kill_tree(child.id());
        let _ = child.wait();
        panic!("no daemon on {}", socket.display());
    }

    pub fn warmed(self, root: &Path) -> Daemon {
        warm_up(&socket(root));
        self
    }

    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(|child| child.id())
    }

    pub fn crash(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGKILL) };
        let _ = child.wait();
    }

    pub fn stop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        let pid = child.id() as libc::pid_t;
        unsafe { libc::kill(pid, libc::SIGTERM) };
        let deadline = Instant::now() + Duration::from_secs(10);
        while alive(pid) && Instant::now() < deadline {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        kill_tree(child.id());
        let _ = child.wait();
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn connect(root: &Path, kind: ClientKind) -> Client {
    Client::connect(&socket(root), kind, "0.1.0").unwrap()
}

pub fn notchling(root: &Path, home: &Path, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_notchling"))
        .args(args)
        .env("NOTCHLING_DATA_ROOT", root)
        .env("HOME", home)
        .env_remove(notchling_local_api::APP_TIER_PATHS_ENV)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

pub const BRAIN_ENV: &str = "NOTCHLING_BOT_BRAIN";

pub fn fake_brain(root: &Path) -> std::path::PathBuf {
    root.join("fake-brain.sh")
}

pub fn fake_brain_log(root: &Path) -> std::path::PathBuf {
    root.join("fake-brain.log")
}

pub fn install_fake_brain(root: &Path, picks: &str, reply: &str) {
    use std::os::unix::fs::PermissionsExt;
    let path = fake_brain(root);
    std::fs::create_dir_all(root).unwrap();
    let log = fake_brain_log(root).display().to_string();
    let script = [
        "#!/bin/sh".to_string(),
        format!("log='{log}'"),
        "printf 'args: %s\\n' \"$*\" >> \"$log\"".to_string(),
        "case \"$1\" in".to_string(),
        "  delegate-models)".to_string(),
        "    [ \"$2\" = --for ] && [ -n \"$3\" ] && [ \"$4\" = --json ] || exit 3".to_string(),
        format!("    printf '%s\\n' '{picks}' ;;"),
        "  delegate)".to_string(),
        "    prompt=''".to_string(),
        "    while [ $# -gt 0 ]; do [ \"$1\" = --prompt-file ] && prompt=\"$2\"; shift; done"
            .to_string(),
        "    [ -f \"$prompt\" ] || exit 4".to_string(),
        "    printf 'prompt: ' >> \"$log\"; cat \"$prompt\" >> \"$log\"; printf '\\n' >> \"$log\""
            .to_string(),
        format!("    printf '%s\\n' '{reply}' ;;"),
        "  *) exit 5 ;;".to_string(),
        "esac".to_string(),
        String::new(),
    ]
    .join("\n");
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}
