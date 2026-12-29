use super::*;
use crate::late_reply;
use crate::outbox_ops::SendArgs;
use crate::outbox_runners::Delivery;
use notchling_engine::accounts::codex::store::lane::forget_session;
use notchling_engine::tools::codex::turn_lane::LaneIssue;
use notchling_engine::tools::codex::writer;
use notchling_locale::chat;

const DRAFT_PREFIX: &str = "codex-new:";
const MAX_DRAFT_BYTES: usize = 80;

pub(super) fn sent_json(sent: Sent) -> Value {
    match sent {
        Sent::Started { session } => {
            json!({"id": row_id(&session), "session": session, "state": "started"})
        }
        Sent::Queued { session, waiting } => json!({
            "id": row_id(&session), "session": session, "state": "queued", "waiting": waiting
        }),
    }
}

pub(super) fn send_error(e: SendError) -> ApiError {
    match e {
        SendError::NotAllowed => forbidden(ACTING_OFF),
        SendError::DraftStarting => ApiError::new(ErrorCode::Failed, chat::codex_draft_starting()),
        SendError::TurnNotStarted => {
            ApiError::new(ErrorCode::Failed, chat::codex_turn_not_started())
        }
        SendError::Account(issue) => ApiError::new(ErrorCode::Failed, lanes::issue_message(issue)),
        other => ApiError::new(ErrorCode::Failed, other.to_string()),
    }
}

fn options_of(pick: &Pick) -> Option<Value> {
    let mut options = serde_json::Map::new();
    if let Some(model) = &pick.model {
        options.insert("model".into(), json!(model));
    }
    if let Some(effort) = &pick.effort {
        options.insert("effort".into(), json!(effort));
    }
    (!options.is_empty()).then_some(Value::Object(options))
}

fn failed_with(e: ApiError) -> Delivery {
    Delivery::Failed(e.message)
}

impl CodexOps {
    pub(crate) fn attach_outbox(&self, outbox: Arc<OutboxOps>) {
        let _ = self.outbox.set(outbox);
    }

    pub(crate) fn check_session(&self, session: &str) -> Result<(), ApiError> {
        if self.runs.is_running(session) {
            return Ok(());
        }
        if self.rollout(session).is_none() {
            return Err(bad("No such session."));
        }
        self.check_writer(session)
    }

    pub(crate) fn check_known(&self, session: &str) -> Result<(), ApiError> {
        if self.runs.is_running(session) || self.rollout(session).is_some() {
            return Ok(());
        }
        Err(bad("No such session."))
    }

    pub(super) fn check_writer(&self, session: &str) -> Result<(), ApiError> {
        if self.writer_locked(session) && !self.runs.is_running(session) {
            return Err(ApiError::new(
                ErrorCode::Failed,
                chat::codex_open_elsewhere(),
            ));
        }
        Ok(())
    }

    pub(super) fn writer_locked(&self, session: &str) -> bool {
        if writer::locked(&self.setup.codex_home, session) {
            return true;
        }
        let Some(lanes) = self.lanes.get() else {
            return false;
        };
        let extra = lanes.extra_homes();
        writer::locked_in_any(extra.iter().map(PathBuf::as_path), session)
    }

    pub(crate) fn is_busy(&self, session: &str) -> bool {
        self.runs.is_running(session)
            || self.runs.is_moving(session)
            || self.writer_locked(session)
            || self.left_running(session)
    }

    pub(super) fn enqueue(
        &self,
        outbox: &OutboxOps,
        session: &str,
        text: &str,
        pick: &Pick,
    ) -> Result<Value, ApiError> {
        let row = outbox.send(&SendArgs {
            id: row_id(session),
            text: text.to_string(),
            clear_box: false,
            options: options_of(pick),
            via: crate::control_stops::via_of_current(),
        })?;
        Ok(json!({
            "id": row_id(session),
            "session": session,
            "state": "queued",
            "waiting": outbox.position(&row),
            "outboxId": row.id,
        }))
    }

    pub(crate) fn start_turn(
        &self,
        session: &str,
        text: &str,
        options: Option<&Value>,
    ) -> Result<(), Delivery> {
        self.fenced(session).map_err(failed_with)?;
        if self.is_busy(session) {
            return Err(Delivery::Busy);
        }
        let pick = self
            .pick(options.unwrap_or(&Value::Null))
            .map_err(failed_with)?;
        let folder = self.folder_of(session).map_err(failed_with)?;
        let (codex, path) = (self.resolve)().ok_or_else(|| {
            Delivery::Failed("Couldn't find the codex command. Install the Codex CLI first.".into())
        })?;
        self.runs.set_command(codex, Some(path));
        self.runs.set_network(self.network_allowed());
        self.runs.set_chrome(self.chrome_default());
        let request = Request {
            text: text.to_string(),
            session: Some(session.to_string()),
            folder,
            pick,
            chrome: None,
            draft: None,
            start_account: None,
        };
        let before = crate::control_stops::stop_before_in(
            self.outbox.get().map(Arc::as_ref),
            &row_id(session),
        );
        match self.runs.send_if_idle(request) {
            Ok(_) => {
                crate::control_stops::clear_stop_after_in(
                    self.outbox.get().map(Arc::as_ref),
                    &row_id(session),
                    before,
                );
                Ok(())
            }
            Err(
                SendError::Busy | SendError::NotAllowed | SendError::Account(LaneIssue::StoreBusy),
            ) => Err(Delivery::Busy),
            Err(SendError::Cut) => Err(Delivery::Cut),
            Err(other) => Err(failed_with(send_error(other))),
        }
    }

    fn reply_wait(&self) -> Duration {
        Duration::from_millis(self.reply_wait_ms.load(Ordering::SeqCst))
    }

    pub(super) fn draft_arg(args: &Value, new_session: bool) -> Result<Option<String>, ApiError> {
        if args.get("draft").is_none() {
            return Ok(None);
        }
        let draft = text_arg(args, "draft")?;
        if !new_session {
            return Err(bad("draft goes with draft_folder, not an existing session"));
        }
        if !draft.starts_with(DRAFT_PREFIX) || draft.len() > MAX_DRAFT_BYTES {
            return Err(bad("draft is a Codex draft row id (codex-new:<uuid>)"));
        }
        Ok(Some(draft.to_string()))
    }

    pub(super) fn short_arg(
        args: &Value,
        key: &str,
        usage: &str,
    ) -> Result<Option<String>, ApiError> {
        match args.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(id)) if !id.is_empty() && id.len() <= MAX_DRAFT_BYTES => {
                Ok(Some(id.clone()))
            }
            Some(_) => Err(bad(usage)),
        }
    }

    pub(super) fn send_new(
        &self,
        request: Request,
        named: Named,
        job: Option<String>,
    ) -> Result<Value, ApiError> {
        let runs = self.runs.clone();
        let room = self.room.clone();
        let starting = named.starting();
        let link = self.job_link.get().cloned().zip(job);
        let answer = late_reply::run(
            self.reply_wait(),
            move || runs.send(request),
            move |late| {
                if let Some((link, job)) = &link {
                    match &late {
                        Ok(Sent::Started { session } | Sent::Queued { session, .. }) => {
                            link.session_started(job, &row_id(session))
                        }
                        Err(e) => link.start_failed(job, &send_error(e.clone()).message),
                    }
                }
                announce_late(room.as_ref(), &named, late)
            },
            Err(SendError::NotStarted(
                "Couldn't start a thread to send the message".to_string(),
            )),
        );
        match answer {
            Some(sent) => sent.map(sent_json).map_err(send_error),
            None => Ok(starting),
        }
    }

    pub(super) fn delete_session(
        &self,
        session: String,
        codex: PathBuf,
        path: String,
    ) -> Result<Value, ApiError> {
        let job = DeleteJob {
            outbox: self.outbox.get().cloned(),
            runs: self.runs.clone(),
            launcher: self.launcher.clone(),
            room: self.room.clone(),
            codex_home: self.setup.codex_home.to_string_lossy().into_owned(),
            data_dir: self.setup.data_dir.clone(),
            store_lanes: self.store_lanes.get().cloned(),
            lane_homes: self
                .lanes
                .get()
                .map(|lanes| lanes.lane_homes())
                .unwrap_or_default(),
            session: session.clone(),
            codex,
            path,
        };
        let room = self.room.clone();
        let failed = session.clone();
        let answer = late_reply::run(
            self.reply_wait(),
            move || job.run(),
            move |late| {
                if let Err(e) = late {
                    room.publish(
                        topics::TOOLS,
                        topics::CODEX_TURN,
                        &json!({"id": row_id(&failed), "session": failed,
                                "state": "delete_failed", "error": e.message}),
                    );
                }
            },
            Err(ApiError::new(
                ErrorCode::Failed,
                "Couldn't start a thread to delete the session",
            )),
        );
        match answer {
            Some(done) => done.map(|()| json!({"deleted": true})),
            None => Ok(json!({"deleted": false, "state": "deleting"})),
        }
    }
}

pub(super) struct Named {
    pub draft: Option<String>,
    pub start: Option<String>,
}

impl Named {
    fn starting(&self) -> Value {
        let mut reply = json!({"state": "starting", "draft": self.draft});
        if let Some(start) = &self.start {
            reply["start"] = json!(start);
            reply["pid"] = json!(std::process::id());
        }
        reply
    }
}

fn announce_late(room: &dyn Room, named: &Named, late: Result<Sent, SendError>) {
    let Some(draft) = &named.draft else {
        return;
    };
    let mut data = match late {
        Ok(Sent::Started { session } | Sent::Queued { session, .. }) => json!({
            "id": row_id(&session), "session": session, "state": "named", "draft": draft
        }),
        Err(e) => json!({
            "id": Value::Null, "state": "not_started", "draft": draft,
            "error": send_error(e).message
        }),
    };
    if let Some(start) = &named.start {
        data["start"] = json!(start);
    }
    room.publish(topics::TOOLS, topics::CODEX_TURN, &data);
}

struct DeleteJob {
    outbox: Option<Arc<crate::outbox_ops::OutboxOps>>,
    runs: CodexRuns,
    launcher: Arc<dyn Launcher>,
    room: Arc<dyn Room>,
    codex_home: String,
    data_dir: PathBuf,
    store_lanes: Option<Arc<StoreLanes>>,
    lane_homes: Vec<PathBuf>,
    session: String,
    codex: PathBuf,
    path: String,
}

impl DeleteJob {
    fn run(self) -> Result<(), ApiError> {
        if self.runs.is_moving(&self.session) {
            return Err(ApiError::new(
                ErrorCode::Failed,
                chat::codex_delete_running(),
            ));
        }
        let had_run = self.runs.forget(&self.session);
        let until = Instant::now() + STOP_SETTLE;
        if had_run {
            while self.runs.is_running(&self.session) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        let _guard = loop {
            match self.runs.try_begin_move(&self.session) {
                Ok(guard) => break guard,
                Err(_) if self.runs.is_moving(&self.session) => {
                    return Err(ApiError::new(
                        ErrorCode::Failed,
                        chat::codex_delete_running(),
                    ));
                }
                Err(_) if had_run && Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(_) => {
                    return Err(ApiError::new(
                        ErrorCode::Failed,
                        chat::codex_delete_running(),
                    ));
                }
            }
        };
        match notchling_engine::tools::codex::history::bring_home(
            Path::new(&self.codex_home),
            &self.lane_homes,
            &self.session,
        ) {
            Ok(notchling_engine::tools::codex::history::SyncBack::Deferred)
            | Err(notchling_engine::tools::codex::history::StageError::Locked) => {
                return Err(ApiError::new(
                    ErrorCode::Failed,
                    chat::codex_open_elsewhere(),
                ));
            }
            Ok(notchling_engine::tools::codex::history::SyncBack::Io) | Err(_) => {
                return Err(ApiError::new(
                    ErrorCode::Failed,
                    chat::codex_history_pending(),
                ));
            }
            Ok(_) => {}
        }
        let command = Command::from_args(
            &self.codex.to_string_lossy(),
            &["delete".into(), "--force".into(), self.session.clone()],
        )
        .with_env("PATH", Some(&self.path))
        .with_env("CODEX_HOME", Some(&self.codex_home));
        let done = self
            .launcher
            .run(&command, DELETE_TIMEOUT)
            .map_err(|e| ApiError::new(ErrorCode::Failed, e.to_string()))?;
        if done.code != 0 {
            let line = done.stderr.lines().rev().find(|l| !l.trim().is_empty());
            return Err(ApiError::new(
                ErrorCode::Failed,
                line.map_or_else(
                    || format!("codex delete exited with code {}.", done.code),
                    |l| l.trim().to_string(),
                ),
            ));
        }
        notchling_engine::tools::codex::history::forget_set_aside(&self.lane_homes, &self.session);
        self.room.publish(
            topics::TOOLS,
            topics::SESSION_CHANGED,
            &json!({"id": row_id(&self.session), "session": self.session,
                    "row": Value::Null, "deleted": true}),
        );
        if let Some(outbox) = &self.outbox {
            outbox.remove_session(&row_id(&self.session));
        }
        let _ = forget_session(&self.data_dir, &self.session);
        if let Some(lanes) = &self.store_lanes {
            lanes.session_deleted(&self.session);
        }
        Ok(())
    }
}
