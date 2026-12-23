use notchling_engine::vault::exec::{self, Ran, Run, RUN_LIMIT, STOPPED_RUN};
use notchling_local_api::{ApiError, Caller};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub enum Output {
    Captured,
    #[cfg(unix)]
    Live(notchling_engine::vault::live::Streams),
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
            Output::Live(streams) => {
                let exit = notchling_engine::vault::live::run(run, secrets, hide, &streams, still);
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
    Ok(Output::Live(notchling_engine::vault::live::Streams {
        io: one()?,
        err: one()?,
    }))
}

#[cfg(not(unix))]
fn connect(_: &Caller, _: &Value) -> Result<Output, ApiError> {
    Err(ApiError::bad_request(
        "vault.open needs macOS or Linux for now.",
    ))
}
