use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};
use std::time::{Duration, Instant};

use image::RgbaImage;

use crate::chat::image_fit::{self, Fit, Room, MAX_FILE};
use crate::memory_cap;

pub const FLAG: &str = "--draw-svg";

pub const DEADLINE: Duration = Duration::from_secs(5);

pub const LONGEST: Duration = Duration::from_secs(60);

pub const FAILED: i32 = 1;

pub const LATE: i32 = 4;

pub const CRASHED: i32 = 5;

const MEMORY: usize = 1024 * 1024 * 1024;

const STACK: usize = 64 * 1024 * 1024;

const AT_ONCE: usize = 2;

const HEADER: usize = 8;

const LENGTH: usize = 8;

const LOOK: Duration = Duration::from_millis(1);

const STEP: Duration = Duration::from_millis(10);

const KEPT: [&str; 3] = ["HOME", "USERPROFILE", "SYSTEMROOT"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Unread,
    TooBig,
    Start,
    Late,
    Ended(Option<i32>),
    Answer,
}

impl Refusal {
    pub fn temporary(self) -> bool {
        matches!(self, Refusal::Start | Refusal::Late | Refusal::Ended(None))
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Unread => to.write_str("the file can't be read"),
            Refusal::TooBig => to.write_str("the file is too big"),
            Refusal::Start => to.write_str("the drawing helper didn't start"),
            Refusal::Late => to.write_str("the drawing took too long"),
            Refusal::Ended(Some(code)) => write!(to, "the drawing helper ended with {code}"),
            Refusal::Ended(None) => to.write_str("the drawing helper ended early"),
            Refusal::Answer => to.write_str("the drawing helper sent no picture"),
        }
    }
}

#[derive(Default)]
struct Queue {
    taken: usize,
    waiting: Vec<Waker>,
}

#[derive(Default)]
struct Turns(Mutex<Queue>);

struct Turn<'a>(&'a Turns);

impl Turns {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn take(&self) -> Turn<'_> {
        std::future::poll_fn(|cx| {
            let mut queue = self.queue();
            if queue.taken < AT_ONCE {
                queue.taken += 1;
                return Poll::Ready(Turn(self));
            }
            queue.waiting.push(cx.waker().clone());
            Poll::Pending
        })
        .await
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let waiting = {
            let mut queue = self.0.queue();
            queue.taken -= 1;
            std::mem::take(&mut queue.waiting)
        };
        waiting.into_iter().for_each(Waker::wake);
    }
}

struct Reaped(Child);

impl Reaped {
    fn answer(
        &mut self,
        got: &Receiver<Option<RgbaImage>>,
        by: Instant,
    ) -> Result<Option<RgbaImage>, Refusal> {
        loop {
            match got.recv_timeout(STEP) {
                Ok(drawn) => return Ok(drawn),
                Err(RecvTimeoutError::Disconnected) => return Ok(None),
                Err(RecvTimeoutError::Timeout) => {}
            }
            let failed = matches!(self.0.try_wait(), Ok(Some(status)) if !status.success());
            if failed {
                return Ok(None);
            }
            if Instant::now() >= by {
                return Err(Refusal::Late);
            }
        }
    }

    fn ended(&mut self, by: Instant) -> Option<ExitStatus> {
        loop {
            if let Some(status) = self.0.try_wait().ok()? {
                return Some(status);
            }
            if Instant::now() >= by {
                return None;
            }
            std::thread::sleep(LOOK);
        }
    }
}

impl Drop for Reaped {
    fn drop(&mut self) {
        if self.0.kill().is_ok() {
            self.0.wait().ok();
        }
    }
}

pub struct Helper {
    program: Option<PathBuf>,
    args: Vec<OsString>,
    deadline: Duration,
    turns: Turns,
}

impl Helper {
    pub fn new(program: PathBuf, args: Vec<OsString>, deadline: Duration) -> Helper {
        Helper {
            program: Some(program),
            args,
            deadline: deadline.min(LONGEST),
            turns: Turns::default(),
        }
    }

    pub fn own() -> Helper {
        Helper {
            program: std::env::current_exe().ok(),
            args: Vec::new(),
            deadline: DEADLINE,
            turns: Turns::default(),
        }
    }

    pub async fn draw(
        &self,
        bytes: impl FnOnce() -> Option<Vec<u8>>,
        room: Room,
    ) -> Result<RgbaImage, Refusal> {
        let _turn = self.turns.take().await;
        let bytes = bytes().ok_or(Refusal::Unread)?;
        if bytes.len() as u64 > MAX_FILE {
            return Err(Refusal::TooBig);
        }
        self.run(bytes, room)
    }

    fn command(&self, room: Room) -> Option<Command> {
        let mut command = Command::new(self.program.as_ref()?);
        command
            .args(&self.args)
            .arg(FLAG)
            .arg(room.width.to_string())
            .arg(room.height.to_string())
            .arg(match room.fit {
                Fit::Cover => "cover",
                Fit::Contain => "contain",
            })
            .arg(self.deadline.as_millis().to_string())
            .env_clear()
            .envs(KEPT.iter().filter_map(|name| {
                let value = std::env::var_os(name)?;
                Some((name, value))
            }))
            .current_dir(std::path::Component::RootDir.as_os_str())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        Some(command)
    }

    fn run(&self, bytes: Vec<u8>, room: Room) -> Result<RgbaImage, Refusal> {
        let by = Instant::now() + self.deadline;
        let mut command = self.command(room).ok_or(Refusal::Start)?;
        let mut child = Reaped(command.spawn().map_err(|_| Refusal::Start)?);
        let mut to = child.0.stdin.take().ok_or(Refusal::Start)?;
        let from = child.0.stdout.take().ok_or(Refusal::Start)?;
        std::thread::Builder::new()
            .spawn(move || {
                to.write_all(&(bytes.len() as u64).to_le_bytes())?;
                to.write_all(&bytes)
            })
            .map_err(|_| Refusal::Start)?;
        let (send, got) = mpsc::channel();
        std::thread::Builder::new()
            .spawn(move || send.send(picture(from)))
            .map_err(|_| Refusal::Start)?;
        let drawn = child.answer(&got, by)?;
        let status = child.ended(by).ok_or(Refusal::Late)?;
        match status.code() {
            Some(0) => drawn.ok_or(Refusal::Answer),
            Some(LATE) => Err(Refusal::Late),
            code => Err(Refusal::Ended(code)),
        }
    }
}

fn picture(mut from: impl Read) -> Option<RgbaImage> {
    let mut head = [0; HEADER];
    from.read_exact(&mut head).ok()?;
    let (width, height) = head.split_at(HEADER / 2);
    let width = u32::from_le_bytes(width.try_into().ok()?);
    let height = u32::from_le_bytes(height.try_into().ok()?);
    let mut pixels = vec![0; image_fit::canvas(width, height)?];
    from.read_exact(&mut pixels).ok()?;
    RgbaImage::from_raw(width, height, pixels)
}

pub fn order(width: &str, height: &str, fit: &str, millis: &str) -> Option<(Room, Duration)> {
    let room = Room {
        width: width.parse().ok().filter(|side| *side > 0)?,
        height: height.parse().ok().filter(|side| *side > 0)?,
        fit: match fit {
            "cover" => Fit::Cover,
            "contain" => Fit::Contain,
            _ => return None,
        },
    };
    let deadline = Duration::from_millis(millis.parse().ok()?);
    (!deadline.is_zero() && deadline <= LONGEST).then_some((room, deadline))
}

fn from_stdin(room: Room) -> Option<RgbaImage> {
    let mut from = io::stdin().lock();
    let mut length = [0; LENGTH];
    from.read_exact(&mut length).ok()?;
    let length = u64::from_le_bytes(length);
    if length > MAX_FILE {
        return None;
    }
    let mut bytes = vec![0; length as usize];
    from.read_exact(&mut bytes).ok()?;
    image_fit::vector(&bytes, room).ok()
}

fn answer(to: &mut impl Write, picture: &RgbaImage) -> io::Result<()> {
    to.write_all(&picture.width().to_le_bytes())?;
    to.write_all(&picture.height().to_le_bytes())?;
    to.write_all(picture.as_raw())?;
    to.flush()
}

#[cfg(unix)]
fn crash_without_report() {
    extern "C" fn end(_: libc::c_int) {
        unsafe { libc::_exit(CRASHED) }
    }
    let crashes = [
        libc::SIGABRT,
        libc::SIGBUS,
        libc::SIGFPE,
        libc::SIGILL,
        libc::SIGSEGV,
        libc::SIGTRAP,
    ];
    for crash in crashes {
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = end as *const () as libc::sighandler_t;
            action.sa_flags = libc::SA_ONSTACK;
            libc::sigaction(crash, &action, std::ptr::null_mut());
        }
    }
}

#[cfg(not(unix))]
fn crash_without_report() {}

pub fn serve(room: Room, deadline: Duration) -> i32 {
    crash_without_report();
    memory_cap::set(MEMORY);
    std::panic::set_hook(Box::new(|_| {}));
    let (send, drawn) = mpsc::channel();
    let drawing = std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || send.send(from_stdin(room)));
    if drawing.is_err() {
        return FAILED;
    }
    match drawn.recv_timeout(deadline) {
        Ok(Some(picture)) => match answer(&mut io::stdout().lock(), &picture) {
            Ok(()) => 0,
            Err(_) => FAILED,
        },
        Ok(None) | Err(RecvTimeoutError::Disconnected) => FAILED,
        Err(RecvTimeoutError::Timeout) => LATE,
    }
}

#[cfg(test)]
#[path = "svg_helper_tests.rs"]
mod tests;
