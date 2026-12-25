use super::spawn_retrying;
use notchling_local_api::{Client, ClientKind};
use std::ops::{Deref, DerefMut};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};

const END_WHEN_STDIN_CLOSES: &str = r#"
read -r line
kill "$1" 2>/dev/null || exit 0
for left in 1 2 3 4 5 6 7 8 9 10; do
    sleep 0.5
    kill -0 "$1" 2>/dev/null || exit 0
done
kill -9 "$1" 2>/dev/null
"#;

pub struct Tether(Child);

impl Tether {
    pub fn on(pid: u32) -> Tether {
        Tether(spawn_retrying(
            Command::new("/bin/sh")
                .args(["-c", END_WHEN_STDIN_CLOSES, "sh", &pid.to_string()])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0),
        ))
    }

    pub fn on_daemon_at(socket: &Path) -> Tether {
        let status = Client::connect(socket, ClientKind::Cli, "0.1.0")
            .and_then(|mut client| client.status())
            .unwrap();
        Tether::on(status.pid)
    }
}

impl Drop for Tether {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub struct Tethered {
    child: Child,
    _tether: Tether,
}

impl Tethered {
    pub fn spawn(command: &mut Command) -> Tethered {
        let child = spawn_retrying(command);
        let _tether = Tether::on(child.id());
        Tethered { child, _tether }
    }
}

impl Deref for Tethered {
    type Target = Child;

    fn deref(&self) -> &Child {
        &self.child
    }
}

impl DerefMut for Tethered {
    fn deref_mut(&mut self) -> &mut Child {
        &mut self.child
    }
}

impl Drop for Tethered {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
