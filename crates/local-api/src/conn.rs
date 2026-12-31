use crate::fit::shortened;
use crate::framing::{encode_within, FrameError, LineReader, MAX_LINE, MAX_LONG_LINE, MIN_LINE};
use crate::outgoing::{Lines, Outgoing};
use crate::peer::{same_user, PeerInfo};
use crate::server::{
    AgentCall, AgentIdentity, Caller, Limits, OpHome, OpSpec, Shared, Slot, WRITE_THREAD,
};
use crate::transport::{self, Stream};
use crate::wire::{
    err_reply, ok_reply, ops, topics, ApiError, ClientKind, ErrorCode, Hello, HelloReply, Request,
    Subscribe, Tier, API_VERSION,
};
use notchling_events::kinds::choices::AgentResult;
use notchling_events::kinds::security::{PeerWhy, RefusedWhy, UnservedWhy};
use notchling_events::scope::{self, Scope};
use notchling_events::spec::Outcome;
use notchling_events::{Actor, ActorTier, Exe, Ref, Via};
use serde_json::{Map, Value};
use std::io::{ErrorKind, Write};
use std::net::Shutdown;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(crate) const HOOK_IDLE: Duration = Duration::from_secs(10);

pub(crate) fn serve(stream: Stream, shared: Arc<Shared>, slot: Slot) {
    let peer = match transport::peer(&stream) {
        Ok(peer) => peer,
        Err(e) => {
            shared.unknown_peer(PeerWhy::PeerUnknown, None);
            shared.socket_failed(&stream, &e);
            return;
        }
    };
    if !same_user(peer.uid, shared.my_uid) {
        shared.unknown_peer(PeerWhy::OtherUser, peer.exe.as_deref());
        return;
    }
    if slot.reserved && shared.allowlist.tier_of(peer.exe.as_deref()) != Tier::App {
        shared.unserved(UnservedWhy::KeptForApp, None);
        return;
    }
    let limits = shared.limits;
    let timeouts = stream
        .set_read_timeout(Some(limits.tick))
        .and_then(|()| stream.set_write_timeout(Some(limits.write_within)));
    if let Err(e) = timeouts {
        shared.socket_failed(&stream, &e);
        return;
    }
    let stream = Arc::new(stream);
    let (out, lines) = Outgoing::new(limits.queue);
    let answered = Arc::new(AtomicBool::new(false));
    let writer = {
        let (stream, shared, answered) = (stream.clone(), shared.clone(), answered.clone());
        move || write_loop(&stream, lines, &shared, &answered)
    };
    let writer = match shared.start_thread(WRITE_THREAD, writer) {
        Ok(writer) => writer,
        Err(e) => {
            shared.unserved(UnservedWhy::NoThread, Some(&e));
            return;
        }
    };
    let _unanswered = Unanswered {
        shared: &shared,
        answered: &answered,
    };
    let id = shared.hub.add(Tier::Agent, out.clone(), stream.clone());
    let mut session = Session {
        id,
        tier: Tier::Agent,
        at_accept: peer,
        at_hello: None,
        probe: stream.clone(),
        kind: None,
        max_line: MAX_LINE,
        out,
        shared: shared.clone(),
        accepted: Instant::now(),
        reserved: slot.reserved,
        subscribed: false,
        last_request: Instant::now(),
        identity: None,
    };
    session.read_loop(LineReader::new(&*stream));
    drop(session);
    let _ = writer.join();
    let _ = stream.shutdown(Shutdown::Both);
    drop(slot);
}

struct Unanswered<'a> {
    shared: &'a Shared,
    answered: &'a AtomicBool,
}

impl Drop for Unanswered<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() && !self.answered.load(Ordering::SeqCst) {
            self.shared.unserved(UnservedWhy::Failed, None);
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shared.hub.forget(self.id);
        if self.kind.is_some() && self.tier == Tier::App {
            self.shared
                .presence
                .on_close(self.at_accept.pid, Instant::now());
        }
    }
}

fn write_loop(stream: &Stream, lines: Lines, shared: &Shared, answered: &AtomicBool) {
    let mut out = stream;
    let done = lines.write_each(|line| {
        out.write_all(line)?;
        if !answered.swap(true, Ordering::SeqCst) {
            shared.unserved.served();
        }
        Ok(())
    });
    if let Err(e) = done {
        if !answered.load(Ordering::SeqCst) && !clients_doing(&e) {
            shared.unserved(UnservedWhy::SocketError, Some(&e));
        }
        let _ = stream.shutdown(Shutdown::Both);
    }
}

fn clients_doing(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        ErrorKind::BrokenPipe
            | ErrorKind::ConnectionReset
            | ErrorKind::NotConnected
            | ErrorKind::WouldBlock
            | ErrorKind::TimedOut
    )
}

struct Session {
    id: u64,
    tier: Tier,
    at_accept: PeerInfo,
    at_hello: Option<PeerInfo>,
    probe: Arc<Stream>,
    kind: Option<ClientKind>,
    max_line: usize,
    out: Outgoing,
    shared: Arc<Shared>,
    accepted: Instant,
    reserved: bool,
    subscribed: bool,
    last_request: Instant,
    identity: Option<AgentIdentity>,
}

impl Session {
    fn read_loop(&mut self, mut reader: LineReader<&Stream>) {
        let limits = self.shared.limits;
        loop {
            if self.shared.stopping() {
                return;
            }
            match reader.next_line() {
                Ok(Some(line)) => {
                    let going = self.on_line(&line);
                    self.last_request = Instant::now();
                    if !going {
                        return;
                    }
                }
                Ok(None) => return,
                Err(e) if e.is_timeout() => {}
                Err(FrameError::Io(e)) => {
                    if self.kind.is_none() && !clients_doing(&e) {
                        self.shared.socket_failed(&self.probe, &e);
                    }
                    return;
                }
                Err(FrameError::TooLong | FrameError::PartialAtEof) => return,
            }
            if self.kind.is_none() && self.accepted.elapsed() > limits.hello_within {
                return;
            }
            if self.idle_over(&limits) {
                return;
            }
            if reader
                .partial_since()
                .is_some_and(|t| t.elapsed() > limits.line_within)
            {
                return;
            }
        }
    }

    fn idle_over(&self, limits: &Limits) -> bool {
        let Some(kind) = self.kind else {
            return false;
        };
        if self.subscribed {
            return false;
        }
        let within = match kind {
            ClientKind::Hook => limits.idle_within.min(HOOK_IDLE),
            _ => limits.idle_within,
        };
        self.last_request.elapsed() > within
    }

    fn send(&self, op: &str, value: &Value) -> bool {
        let max = self.max_line;
        let line = encode_within(value, max)
            .or_else(|| {
                let mut line = shortened(op, value.as_object()?, "ok", value.get("ok")?, max)?;
                line.push(b'\n');
                Some(line)
            })
            .or_else(|| {
                let id = value.get("id").and_then(Value::as_u64).unwrap_or(0);
                let error = ApiError::internal("the reply is over the line size cap");
                encode_within(&err_reply(id, &error), max)
            });
        line.is_some_and(|line| self.out.send(line))
    }

    fn reply(&self, id: u64, result: Result<Value, ApiError>) -> bool {
        self.reply_with(id, "", result, Map::new())
    }

    fn reply_with(
        &self,
        id: u64,
        op: &str,
        result: Result<Value, ApiError>,
        extras: Map<String, Value>,
    ) -> bool {
        match result {
            Ok(value) => {
                let mut line = ok_reply(id, value);
                if let Value::Object(fields) = &mut line {
                    for (key, value) in extras {
                        if !matches!(key.as_str(), "id" | "ok" | "err") {
                            fields.entry(key).or_insert(value);
                        }
                    }
                }
                self.send(op, &line)
            }
            Err(e) => self.send(op, &err_reply(id, &e)),
        }
    }

    fn on_line(&mut self, line: &[u8]) -> bool {
        self.last_request = Instant::now();
        let request = match Request::parse(line) {
            Ok(request) => request,
            Err((id, e)) => {
                return self.reply(id, Err(e)) && self.kind.is_some();
            }
        };
        let id = request.id;
        if self.kind.is_none() {
            if request.op != ops::HELLO {
                self.reply(id, Err(ApiError::bad_request("the first op must be hello")));
                return false;
            }
            return self.hello(id, &request.args);
        }
        let _scope = scope::enter(self.scope());
        match request.op.as_str() {
            ops::HELLO => self.reply(id, Err(ApiError::bad_request("hello was already said"))),
            op @ ops::DAEMON_STATUS => {
                let status = self.may_call(op).and_then(|()| {
                    serde_json::to_value(self.shared.status())
                        .map_err(|e| ApiError::internal(e.to_string()))
                });
                self.reply(id, status)
            }
            op @ ops::EVENTS_SUBSCRIBE => {
                let result = self.may_call(op);
                let result = result.and_then(|()| self.subscribe(&request.args));
                self.reply(id, result)
            }
            op => {
                let (result, extras) = self.dispatch(op, &request.args);
                self.reply_with(id, op, result, extras)
            }
        }
    }

    fn hello(&mut self, id: u64, args: &Value) -> bool {
        let hello: Hello = match serde_json::from_value(args.clone()) {
            Ok(hello) => hello,
            Err(e) => {
                self.reply(id, Err(ApiError::bad_request(format!("bad hello: {e}"))));
                return false;
            }
        };
        if hello.client == ClientKind::Node {
            self.reply(
                id,
                Err(ApiError::bad_request("cluster nodes never use this socket")),
            );
            return false;
        }
        if hello.api != API_VERSION {
            let message = format!(
                "api {} is not served; this daemon speaks {API_VERSION}",
                hello.api
            );
            self.reply(id, Err(ApiError::bad_request(message)));
            return false;
        }
        let said = hello.max_line.unwrap_or(MAX_LINE);
        if said < MIN_LINE {
            let message = format!("maxLine is at least {MIN_LINE}");
            self.reply(id, Err(ApiError::bad_request(message)));
            return false;
        }
        self.max_line = said.min(MAX_LONG_LINE);
        let now = transport::peer(&self.probe).ok();
        self.tier = self
            .shared
            .allowlist
            .tier_for(&self.at_accept, now.as_ref());
        let listed = |p: Option<&PeerInfo>| {
            p.is_some_and(|p| self.shared.allowlist.tier_of(p.exe.as_deref()) == Tier::App)
        };
        let refused =
            self.tier != Tier::App && (listed(Some(&self.at_accept)) || listed(now.as_ref()));
        self.at_hello = now;
        if refused {
            self.shared.refused(
                ops::HELLO,
                Some(self.tier),
                self.peer(),
                RefusedWhy::PeerChanged,
                None,
            );
        }
        if self.reserved && self.tier != Tier::App {
            self.shared.unserved(UnservedWhy::KeptForApp, None);
            return false;
        }
        if self.tier == Tier::Agent {
            let pid = self.at_hello.as_ref().map_or(self.at_accept.pid, |p| p.pid);
            self.identity = Some(self.shared.handler.identity_of(pid));
        }
        if self.tier == Tier::App {
            let attached = self.shared.presence.on_hello(
                self.at_accept.pid,
                &hello.version,
                self.peer(),
                Instant::now(),
            );
            if let Some(attached) = attached {
                self.shared.push_event(&attached, Outcome::Info);
            }
        }
        self.kind = Some(hello.client);
        self.shared
            .hub
            .hello(self.id, hello.client, self.tier, self.max_line);
        let reply = HelloReply {
            api: API_VERSION,
            daemon: self.shared.version.clone(),
            tier: self.tier,
        };
        let value = serde_json::to_value(reply).map_err(|e| ApiError::internal(e.to_string()));
        self.reply(id, value)
    }

    fn subscribe(&mut self, args: &Value) -> Result<Value, ApiError> {
        let subscribe: Subscribe = serde_json::from_value(args.clone())
            .map_err(|e| ApiError::bad_request(format!("bad subscribe: {e}")))?;
        let scoped = subscribe
            .topics
            .iter()
            .any(|t| t.starts_with(topics::MINE_PREFIX));
        if let Some(reserved) = subscribe.topics.iter().find_map(|t| match t.as_str() {
            topics::MINE_JOBS => Some(5),
            topics::MINE_SESSIONS => Some(4),
            _ => None,
        }) {
            return Err(ApiError::bad_request("This topic is not available yet.")
                .with_data(serde_json::json!({"reason": "not_yet", "phase": reserved})));
        }
        let known = self.shared.handler.topics();
        if let Some(bad) = subscribe
            .topics
            .iter()
            .find(|t| !known.contains(&t.as_str()) && !topics::SCOPED.contains(&t.as_str()))
        {
            return Err(
                ApiError::bad_request(format!("no topic named {bad}")).with_reason("unknown_topic")
            );
        }
        let owner = self
            .identity
            .as_ref()
            .filter(|i| i.verified)
            .and_then(|i| i.session.clone());
        if scoped && owner.is_none() {
            self.shared.refused(
                ops::EVENTS_SUBSCRIBE,
                Some(self.tier),
                self.peer(),
                RefusedWhy::Forbidden,
                None,
            );
            return Err(ApiError::new(
                ErrorCode::Forbidden,
                "Only an agent inside a Notchling session can follow its own topics.",
            )
            .with_reason("no_session"));
        }
        let app_only = subscribe
            .topics
            .iter()
            .any(|t| self.shared.handler.topic_tier(t) == Tier::App);
        if app_only && (self.tier != Tier::App || !self.still_the_hello_process()) {
            let result = if self.tier == Tier::App {
                "peer_changed"
            } else {
                "forbidden"
            };
            let why = if result == "peer_changed" {
                RefusedWhy::PeerChanged
            } else {
                RefusedWhy::Forbidden
            };
            self.shared.refused(
                ops::EVENTS_SUBSCRIBE,
                Some(self.tier),
                self.peer(),
                why,
                None,
            );
            return Err(ApiError::new(
                ErrorCode::Forbidden,
                "only the Notchling app may follow this topic",
            ));
        }
        let reads_as_app = self.tier == Tier::App && self.still_the_hello_process();
        self.shared
            .hub
            .subscribe(self.id, &subscribe.topics, owner.as_deref(), reads_as_app);
        self.subscribed |= !subscribe.topics.is_empty();
        Ok(serde_json::json!({ "topics": subscribe.topics }))
    }

    fn caller(&self) -> Caller {
        Caller {
            tier: self.tier,
            client: self.kind.unwrap_or(ClientKind::Cli),
            peer: self.peer().map(Path::to_path_buf),
            pid: transport::peer(&self.probe).ok().map(|p| p.pid),
        }
    }

    fn may_call(&self, op: &str) -> Result<(), ApiError> {
        self.shared.handler.may_call(&self.caller(), op)
    }

    fn dispatch(&self, op: &str, args: &Value) -> (Result<Value, ApiError>, Map<String, Value>) {
        let mut extras = Map::new();
        let result = self.dispatch_into(op, args, &mut extras);
        (result, extras)
    }

    fn dispatch_into(
        &self,
        op: &str,
        args: &Value,
        extras: &mut Map<String, Value>,
    ) -> Result<Value, ApiError> {
        let handler = &self.shared.handler;
        let Some(spec) = handler.spec(op) else {
            return Err(ApiError::new(
                ErrorCode::UnknownOp,
                format!("no op named {op}"),
            ));
        };
        if spec.tier == Tier::App && self.tier != Tier::App {
            self.shared.refused(
                op,
                Some(self.tier),
                self.peer(),
                RefusedWhy::Forbidden,
                None,
            );
            let (message, data) = handler.agent_path(op).unwrap_or_else(|| {
                (
                    "only the Notchling app may do this".to_string(),
                    serde_json::json!({"reason": "app_only"}),
                )
            });
            return Err(ApiError::new(ErrorCode::Forbidden, message).with_data(data));
        }
        if spec.tier == Tier::App && !self.still_the_hello_process() {
            self.shared.refused(
                op,
                Some(self.tier),
                self.peer(),
                RefusedWhy::PeerChanged,
                None,
            );
            return Err(ApiError::new(
                ErrorCode::Forbidden,
                "this request didn't come from the process that said hello",
            ));
        }
        if spec.approval && !self.shared.hub.app_attached() {
            self.shared.refused(
                op,
                Some(self.tier),
                self.peer(),
                RefusedWhy::NeedsApproval,
                None,
            );
            if spec.records_agent_call() {
                let who = self.who();
                self.shared.agent_called(
                    op,
                    &who,
                    AgentResult::Refused,
                    Some(ErrorCode::NeedsApproval),
                    None,
                    Instant::now(),
                );
                self.name_the_agent(&who);
            }
            return Err(ApiError::new(
                ErrorCode::NeedsApproval,
                "this needs approval in the Notchling app, and the app isn't attached",
            )
            .with_reason("no_app"));
        }
        let caller = self.caller();
        let started = Instant::now();
        let _ = scope::take_consent();
        let bound = crate::bound::bind(self.identity.clone());
        let watched = crate::still_there::watch(&self.probe);
        let called = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            match handler.may_call(&caller, op) {
                Ok(()) => handler.call_with_extras(&caller, op, args),
                Err(refused) => (Err(refused), Map::new()),
            }
        }));
        drop(watched);
        drop(bound);
        let (result, more) = match called {
            Ok(done) => done,
            Err(panic) => {
                let _ = scope::take_consent();
                let _ = scope::take_recorded();
                if spec.records_agent_call() {
                    let failed = Err(ApiError::new(ErrorCode::Failed, "the handler failed"));
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        self.record_agent_call(op, args, &failed, started)
                    }));
                }
                std::panic::resume_unwind(panic);
            }
        };
        *extras = more;
        if spec.records_agent_call() {
            self.record_agent_call(op, args, &result, started);
        }
        if !scope::take_recorded() {
            self.record_generic(op, args, &spec, &result, started);
        }
        result
    }

    fn who(&self) -> AgentIdentity {
        self.identity.clone().unwrap_or_else(AgentIdentity::shell)
    }

    fn name_the_agent(&self, who: &AgentIdentity) {
        self.shared.handler.agent_called(&AgentCall {
            scope: scope::current(),
            identity: who.clone(),
            pid: self
                .at_hello
                .as_ref()
                .map_or(self.at_accept.pid, |p| p.pid)
                .into(),
        });
    }

    fn record_agent_call(
        &self,
        op: &str,
        args: &Value,
        result: &Result<Value, ApiError>,
        started: Instant,
    ) {
        let who = self.who();
        let note = scope::take_consent();
        let consent = note.as_ref().map(|(id, _)| id.as_str());
        let dry = args.get("dryRun").and_then(Value::as_bool) == Some(true);
        let (outcome, code) = match result {
            Ok(_) if dry => (AgentResult::DryRun, None),
            Ok(_) if matches!(note, Some((_, scope::ConsentNote::Pending))) => {
                (AgentResult::Pending, None)
            }
            Ok(_) => (AgentResult::Ok, None),
            Err(e) if matches!(e.code, ErrorCode::Forbidden | ErrorCode::NeedsApproval) => {
                (AgentResult::Refused, Some(e.code))
            }
            Err(e) => (AgentResult::Failed, Some(e.code)),
        };
        self.shared
            .agent_called(op, &who, outcome, code, consent, started);
        self.name_the_agent(&who);
    }

    fn record_generic(
        &self,
        op: &str,
        args: &Value,
        spec: &OpSpec,
        result: &Result<Value, ApiError>,
        started: Instant,
    ) {
        let handler = &self.shared.handler;
        match result {
            Err(e) if e.code == ErrorCode::Forbidden => self.shared.refused(
                op,
                Some(self.tier),
                self.peer(),
                RefusedWhy::Forbidden,
                None,
            ),
            Err(e) if e.code == ErrorCode::NeedsApproval => self.shared.refused(
                op,
                Some(self.tier),
                self.peer(),
                RefusedWhy::NeedsApproval,
                None,
            ),
            Err(e) => self.shared.failed(op, e.code, started),
            Ok(_) if spec.tier == Tier::App => {
                let called = match handler.home(op) {
                    OpHome::Called => true,
                    OpHome::Quiet => handler.loud(op, args),
                    OpHome::Kind => false,
                };
                if called {
                    self.shared.called(op, self.tier, started);
                }
            }
            Ok(_) => {}
        }
    }

    fn scope(&self) -> Scope {
        let via = match self.kind {
            Some(ClientKind::App) => Some(Via::App),
            Some(ClientKind::Cli) => Some(Via::Cli),
            Some(ClientKind::Hook) => Some(Via::Hook),
            Some(ClientKind::Node) | None => None,
        };
        let tier = match self.tier {
            Tier::App => ActorTier::App,
            Tier::Agent => ActorTier::Agent,
        };
        let session = match self.tier {
            Tier::Agent => self
                .identity
                .as_ref()
                .and_then(|who| who.session.as_deref())
                .map(Ref::new),
            Tier::App => None,
        };
        Scope {
            op_id: Some(notchling_events::ids::new_op_id()),
            actor: Some(Actor {
                tier,
                via,
                exe: self.peer().map(Exe::from_path),
                device: None,
                session,
            }),
        }
    }

    fn peer(&self) -> Option<&Path> {
        self.at_hello
            .as_ref()
            .unwrap_or(&self.at_accept)
            .exe
            .as_deref()
    }

    fn still_the_hello_process(&self) -> bool {
        match (&self.at_hello, transport::peer(&self.probe)) {
            (Some(at_hello), Ok(now)) => at_hello.same_process(&now),
            _ => false,
        }
    }
}
