use notchling_engine::vault::exec::{self, Ran, Run, RUN_LIMIT, STOPPED_RUN};
use notchling_local_api::{ApiError, Caller};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[cfg(unix)]
pub const LIVE_LIMIT: usize = 24;

#[cfg(unix)]
static LIVE_RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(unix)]
pub struct Seat;

#[cfg(unix)]
impl Seat {
    fn take() -> Result<Seat, ApiError> {
        use std::sync::atomic::Ordering::SeqCst;
        LIVE_RUNS
            .try_update(SeqCst, SeqCst, |running| {
                (running < LIVE_LIMIT).then_some(running + 1)
            })
            .map(|_| Seat)
            .map_err(|running| {
                ApiError::new(
                    notchling_local_api::ErrorCode::Forbidden,
                    format!(
                        "{running} live Vault commands are already running. \
                         One of them must end before another can start."
                    ),
                )
            })
    }
}

#[cfg(unix)]
impl Drop for Seat {
    fn drop(&mut self) {
        LIVE_RUNS.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

pub enum Output {
    Captured,
    #[cfg(unix)]
    Live(notchling_engine::vault::live::Streams, Seat),
}

impl Output {
    pub fn of(live: bool, caller: &Caller, args: &Value) -> Result<Output, ApiError> {
        if live {
            connect(caller, args)
        } else {
            Ok(Output::Captured)
        }
    }

    pub fn run(
        self,
        run: &Run,
        secrets: &BTreeMap<String, String>,
        hide: &BTreeMap<String, String>,
        still: &(dyn Fn() -> bool + Sync),
        stands: &dyn Fn() -> bool,
        last_words: &dyn Fn() -> Option<String>,
    ) -> Value {
        match self {
            Output::Captured => {
                let ran = exec::run(run, secrets, hide, RUN_LIMIT, still);
                if ran.exit != STOPPED_RUN && !stands() {
                    return Ran::stopped().to_json();
                }
                ran.to_json()
            }
            #[cfg(unix)]
            Output::Live(streams, _seat) => {
                use notchling_engine::vault::live;
                let ending = live::Ending {
                    drain: live::DRAIN_LIMIT,
                    last_words,
                };
                let exit = live::run(run, secrets, hide, &streams, still, &ending);
                drop(streams);
                let stopped = exit != STOPPED_RUN && !stands();
                json!({"exit": if stopped { STOPPED_RUN } else { exit }})
            }
        }
    }
}

#[cfg(unix)]
fn connect(caller: &Caller, args: &Value) -> Result<Output, ApiError> {
    use notchling_local_api::{peer, transport};
    let path = args
        .get("io")
        .and_then(Value::as_str)
        .map(std::path::Path::new)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| {
            ApiError::bad_request(
                "vault.open takes {names: [name, …], argv: [program, args…], folder: absolute path, env?: {NAME: text}, io: absolute path of your socket}",
            )
        })?;
    let seat = Seat::take()?;
    let one = || {
        let stream = transport::connect_at_once(path)
            .map_err(|e| ApiError::bad_request(format!("Nothing answers on io: {e}")))?;
        let theirs = transport::peer(&stream)
            .ok()
            .filter(|p| peer::same_user(p.uid, peer::current_uid()) && Some(p.pid) == caller.pid);
        match theirs {
            Some(_) => Ok(stream),
            None => Err(ApiError::bad_request(
                "The socket in io must belong to the process that calls vault.open.",
            )),
        }
    };
    let streams = notchling_engine::vault::live::Streams {
        io: one()?,
        err: one()?,
    };
    Ok(Output::Live(streams, seat))
}

#[cfg(not(unix))]
fn connect(_: &Caller, _: &Value) -> Result<Output, ApiError> {
    Err(ApiError::bad_request(
        "vault.open needs macOS or Linux for now.",
    ))
}
