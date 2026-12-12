use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use notchling_engine::bots::check_job::{
    out_name, runner_command, BUNDLE_FILE, MANIFEST_FILE, MAX_FILE, RESULT_FILE, RUNNER,
};
use notchling_engine::bots::proof::{CheckV1, ResultV1};
use notchling_engine::cluster::blob::safe_name;
use notchling_engine::control::Launcher;
use notchling_local_api::{ApiError, ErrorCode};
use serde_json::{json, Value};

use crate::cluster_blobs::{read_job_file, Blobs};

pub(crate) const NODE_CHECK_START: &str = "check.start";
pub(crate) const NODE_CHECK_STATUS: &str = "check.status";
pub(crate) const NODE_CHECK_TOOLS: &str = "check.tools";
pub(crate) const NODE_CHECK_STOP: &str = "check.stop";

pub(crate) const SELF_TEST_S: u64 = 30;
const EXIT_GRACE_S: u64 = 15;

struct Entry {
    manifest: CheckV1,
    state: &'static str,
    stop: Arc<AtomicBool>,
}

pub(crate) struct CheckNode {
    root: PathBuf,
    runner: PathBuf,
    launcher: Arc<dyn Launcher>,
    blobs: Arc<Blobs>,
    jobs: Arc<Mutex<BTreeMap<String, Entry>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn bad(reason: &'static str) -> ApiError {
    ApiError::bad_request(reason).with_reason(reason)
}

fn fail(reason: &'static str) -> ApiError {
    ApiError::new(ErrorCode::Failed, reason).with_reason(reason)
}

pub(crate) fn job_arg(args: &Value) -> Result<&str, ApiError> {
    args.get("job")
        .and_then(Value::as_str)
        .filter(|job| safe_name(job))
        .ok_or_else(|| bad("bad_job"))
}

fn dir(path: &Path, mode: u32) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        let mut builder = DirBuilder::new();
        builder.mode(mode);
        builder.create(path)?;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
    }
    #[cfg(not(unix))]
    {
        let _ = mode;
        DirBuilder::new().create(path)
    }
}

fn drop_file(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        options.mode(0o640).custom_flags(libc::O_NOFOLLOW);
        let file = options.open(path)?;
        file.set_permissions(fs::Permissions::from_mode(0o640))?;
        Ok(file)
    }
    #[cfg(not(unix))]
    options.open(path)
}

fn is_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}

impl CheckNode {
    pub(crate) fn new(root: PathBuf, launcher: Arc<dyn Launcher>, blobs: Arc<Blobs>) -> Self {
        Self {
            root,
            runner: RUNNER.into(),
            launcher,
            blobs,
            jobs: Arc::default(),
        }
    }

    pub(crate) fn tools(&self) -> Value {
        if !is_dir(&self.root) || !trusted_runner(&self.runner) {
            return json!({"tools": []});
        }
        let mut tools = vec!["runner"];
        if [
            "/opt/notchling/flutter/bin/flutter",
            "/opt/homebrew/bin/flutter",
            "/usr/local/bin/flutter",
        ]
        .iter()
        .any(|path| Path::new(path).is_file())
        {
            tools.push("flutter");
        }
        json!({"tools": tools})
    }

    fn stage(
        &self,
        job: &Path,
        manifest: &CheckV1,
        transfer: Option<&str>,
    ) -> Result<(), ApiError> {
        if !is_dir(&self.root) {
            return Err(fail("runner_unavailable"));
        }
        dir(job, 0o2750).map_err(|_| fail("drop_folder"))?;
        let prepare = || {
            dir(&job.join("out"), 0o2770).map_err(|_| fail("drop_folder"))?;
            let file = drop_file(&job.join(MANIFEST_FILE)).map_err(|_| fail("drop_folder"))?;
            serde_json::to_writer(file, manifest).map_err(|_| fail("bad_manifest"))?;
            if let Some(transfer) = transfer {
                let mut source = File::open(self.blobs.finished(transfer)?)
                    .map_err(|_| fail("bundle_missing"))?;
                let mut dest =
                    drop_file(&job.join(BUNDLE_FILE)).map_err(|_| fail("drop_folder"))?;
                std::io::copy(&mut source, &mut dest).map_err(|_| fail("drop_folder"))?;
            }
            Ok(())
        };
        let result = prepare();
        if let Some(transfer) = transfer {
            self.blobs.discard(transfer);
        }
        if result.is_err() {
            let _ = fs::remove_dir_all(job);
        }
        result
    }

    pub(crate) fn start(&self, args: &Value) -> Result<Value, ApiError> {
        let manifest: CheckV1 =
            serde_json::from_value(args["manifest"].clone()).map_err(|_| bad("bad_manifest"))?;
        let command = runner_command(&manifest).map_err(bad)?;
        let job = &manifest.job;
        let transfer = match args.get("transfer").and_then(Value::as_str) {
            Some(transfer) if !manifest.self_test() && transfer == job => Some(transfer),
            None if manifest.self_test() => None,
            _ => return Err(bad("bad_transfer")),
        };
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut jobs = lock(&self.jobs);
            if let Some(entry) = jobs.get(job) {
                if entry.manifest != manifest {
                    return Err(bad("job_reused"));
                }
                return Ok(json!({"state": entry.state}));
            }
            jobs.insert(
                job.clone(),
                Entry {
                    manifest: manifest.clone(),
                    state: "running",
                    stop: stop.clone(),
                },
            );
        }
        let path = self.root.join(job);
        if let Err(error) = self.stage(&path, &manifest, transfer) {
            lock(&self.jobs).remove(job);
            return Err(error);
        }
        let jobs = self.jobs.clone();
        let launcher = self.launcher.clone();
        let result = std::thread::Builder::new()
            .name("bot-check".into())
            .spawn(move || {
                let timeout = Duration::from_secs(manifest.timeout_s + EXIT_GRACE_S);
                let launched = launcher
                    .run_capped_until(&command, timeout, 4096, &|| stop.load(Ordering::SeqCst));
                let result = read_job_file(&path.join("out").join(RESULT_FILE), MAX_FILE)
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<ResultV1>(&bytes).ok())
                    .filter(|result| result.validate_for(&manifest).is_ok());
                let state = if matches!(
                    launched,
                    Err(notchling_engine::control::LaunchError::Stopped)
                ) {
                    "stopped"
                } else if result.is_some() {
                    "done"
                } else if matches!(
                    launched,
                    Err(notchling_engine::control::LaunchError::Timeout(_))
                ) {
                    "timeout"
                } else {
                    "failed"
                };
                if let Some(entry) = lock(&jobs).get_mut(&manifest.job) {
                    entry.state = state;
                }
            });
        if result.is_err() {
            lock(&self.jobs).remove(job_arg(&json!({"job": args["manifest"]["job"]}))?);
            return Err(fail("runner_unavailable"));
        }
        Ok(json!({"state": "running"}))
    }

    pub(crate) fn status(&self, args: &Value) -> Result<Value, ApiError> {
        let job = job_arg(args)?;
        Ok(json!({"state": lock(&self.jobs).get(job).map_or("lost", |e| e.state)}))
    }

    pub(crate) fn stop(&self, args: &Value) -> Result<Value, ApiError> {
        let job = job_arg(args)?;
        let jobs = lock(&self.jobs);
        let state = match jobs.get(job) {
            Some(entry) if entry.state == "running" => {
                entry.stop.store(true, Ordering::SeqCst);
                "stopping"
            }
            Some(entry) => entry.state,
            None => "lost",
        };
        Ok(json!({"state": state}))
    }

    pub(crate) fn files(&self, args: &Value) -> Result<Value, ApiError> {
        let job = job_arg(args)?;
        if lock(&self.jobs).get(job).is_none_or(|e| e.state != "done") {
            return Err(fail("job_not_done"));
        }
        if let Some(sha) = args["sha"].as_str() {
            let from = args["from"].as_u64().ok_or_else(|| bad("bad_offset"))?;
            return self.blobs.job_file_chunk(job, sha, from);
        }
        let paths = args["paths"]
            .as_array()
            .filter(|p| !p.is_empty() && p.len() <= 8)
            .ok_or_else(|| bad("bad_paths"))?;
        let mut files = Vec::with_capacity(paths.len());
        if !is_dir(&self.root) {
            return Err(fail("drop_folder"));
        }
        for path in paths {
            let path = path.as_str().ok_or_else(|| bad("bad_paths"))?;
            let name = path
                .strip_prefix("out/")
                .filter(|name| out_name(name))
                .ok_or_else(|| bad("bad_paths"))?;
            let bytes = read_job_file(&self.root.join(job).join("out").join(name), MAX_FILE)?;
            let sha = self.blobs.publish_job_file(job, &bytes)?;
            files.push(json!({"path": path, "sha": sha, "size": bytes.len()}));
        }
        Ok(json!({"files": files}))
    }

    pub(crate) fn remove(&self, job: &str) -> Result<bool, ApiError> {
        if lock(&self.jobs)
            .get(job)
            .is_some_and(|e| e.state == "running")
        {
            return Err(fail("job_running"));
        }
        let path = self.root.join(job);
        let existed = if is_dir(&self.root) {
            match fs::remove_dir_all(path) {
                Ok(()) => true,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                Err(_) => return Err(fail("drop_folder")),
            }
        } else {
            false
        };
        self.blobs.remove_job_files(job)?;
        lock(&self.jobs).remove(job);
        Ok(existed)
    }
}

fn trusted_runner(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        path.ancestors().all(|part| {
            fs::symlink_metadata(part).is_ok_and(|meta| {
                let correct = if part == path {
                    meta.is_file() && meta.mode() & 0o111 != 0
                } else {
                    meta.is_dir()
                };
                correct && meta.uid() == 0 && meta.mode() & 0o022 == 0
            })
        })
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

#[cfg(test)]
#[path = "bots_checks_node_tests.rs"]
mod tests;
