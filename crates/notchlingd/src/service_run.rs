use crate::cli::ServiceAction;
use crate::layout_for;
use crate::service;
use crate::LOG_NAME;
use notchling_platform::paths::{process_env, Os};
use std::path::Path;

#[cfg(unix)]
pub(crate) fn current_uid() -> u32 {
    // SAFETY: getuid takes nothing and can't fail.
    unsafe { libc::getuid() }
}

#[cfg(not(unix))]
pub(crate) fn current_uid() -> u32 {
    0
}

pub(crate) fn run_service(action: ServiceAction, dir: Option<&Path>) -> i32 {
    let os = Os::current();
    let Some(layout) = layout_for(None) else {
        return 1;
    };
    let binary = match std::env::current_exe().and_then(std::fs::canonicalize) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("notchling: can't find this binary: {e}");
            return 1;
        }
    };
    let spec = service::ServiceSpec {
        binary,
        log: layout.data_dir.join(LOG_NAME),
    };
    if action == ServiceAction::Print {
        print!("{}", service::render(os, &spec));
        return 0;
    }
    let dir = match dir
        .map(Path::to_path_buf)
        .or_else(|| service::default_dir(os, &process_env))
    {
        Some(d) => d,
        None => {
            eprintln!("notchling: no folder for the service file; pass --dir");
            return 1;
        }
    };
    let uid = current_uid();
    match action {
        ServiceAction::Install => match service::install(os, &spec, &dir) {
            Ok(path) => {
                println!("Wrote {}", path.display());
                println!("Load it with: {}", service::load_command(os, &path, uid));
                0
            }
            Err(e) => {
                eprintln!("notchling: {e}");
                1
            }
        },
        ServiceAction::Uninstall => {
            let path = dir.join(service::file_name(os));
            println!(
                "Unload it first with: {}",
                service::unload_command(os, &path, uid)
            );
            match service::uninstall(os, &dir) {
                Ok(Some(path)) => {
                    println!("Removed {}", path.display());
                    0
                }
                Ok(None) => {
                    println!("No service file in {}", dir.display());
                    0
                }
                Err(e) => {
                    eprintln!("notchling: {e}");
                    1
                }
            }
        }
        ServiceAction::Print => 0,
    }
}
