use super::*;
use crate::testutil::Scratch;
#[cfg(unix)]
use notchling_engine::sessions::{AgentGroup, AgentTarget};
use std::sync::atomic::AtomicUsize;

fn quick() -> Backoff {
    Backoff {
        first: Duration::from_millis(20),
        max: Duration::from_millis(80),
    }
}

#[cfg(unix)]
fn agent(id: &str) -> Agent {
    Agent {
        id: id.into(),
        name: format!("name {id}"),
        project: "p".into(),
        cwd: "/w/p".into(),
        group: AgentGroup::Working,
        label: "Working".into(),
        detail: None,
        since_ms: 1_000,
        target: AgentTarget::Job(id.into()),
        suggested_reply: None,
        transcript_path: None,
        host: "Background".into(),
        headless: false,
        config_dir: None,
        command: None,
        resume_session_id: None,
        at_prompt: false,
        node: None,
        worktree_path: None,
        blocker: None,
    }
}

#[cfg(unix)]
fn ids(view: &View) -> Vec<String> {
    view.agents.iter().flatten().map(|a| a.id.clone()).collect()
}

fn wait_for(source: &SessionSource, what: &str, ok: impl Fn(&View) -> bool) -> View {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let view = source.view();
        if ok(&view) {
            return view;
        }
        assert!(Instant::now() < end, "waited for {what}; saw {view:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn real_root(data_dir: &Path) -> DataRoot {
    DataRoot {
        claude_dir: data_dir.join("claude"),
        data_dir: data_dir.to_path_buf(),
        codex_dir: data_dir.join("codex"),
        antigravity_dir: data_dir.join("antigravity-cli"),
        home: data_dir.to_path_buf(),
        fixture: None,
    }
}

fn failing_starter(calls: &Arc<AtomicUsize>) -> Starter {
    let calls = calls.clone();
    Arc::new(move |_| {
        calls.fetch_add(1, Ordering::SeqCst);
        Err(ClientError::Timeout)
    })
}

#[test]
fn a_catalog_reply_is_read_for_its_models_and_an_empty_or_odd_one_is_ignored() {
    use notchling_engine::catalog::{Catalog, Tool};
    let models = Catalog::built_in().models(Tool::Claude, &[]);
    let reply = serde_json::json!({"tool": "claude", "models": models, "fetchedAt": 1.0});
    assert_eq!(parse_catalog(&reply), Some(models));
    assert_eq!(parse_catalog(&serde_json::json!({"models": []})), None);
    assert_eq!(parse_catalog(&serde_json::json!({"models": "x"})), None);
    assert_eq!(parse_catalog(&serde_json::json!({})), None);
}

#[test]
fn the_catalog_is_read_when_asked_and_at_least_hourly() {
    let last = Instant::now();
    assert!(!catalog_due(last, last, false));
    assert!(!catalog_due(last, last + Duration::from_secs(3599), false));
    assert!(catalog_due(last, last + Duration::from_secs(3600), false));
    assert!(catalog_due(last, last, true));
    assert!(!catalog_due(last + Duration::from_secs(5), last, false));
}

#[test]
fn a_catalog_change_names_the_tool_to_read_again_for_every_tool() {
    use notchling_engine::catalog::Tool;
    for tool in Tool::PROVIDERS {
        let data = serde_json::json!({"tool": tool.name()});
        assert_eq!(changed_tool(topics::CATALOG_CHANGED, &data), Some(tool));
        assert_eq!(changed_tool(topics::SESSION_CHANGED, &data), None);
    }
    let odd = serde_json::json!({"tool": "gemini"});
    assert_eq!(changed_tool(topics::CATALOG_CHANGED, &odd), None);
    assert_eq!(
        changed_tool(topics::CATALOG_CHANGED, &serde_json::json!({})),
        None
    );
}

#[test]
fn backoff_doubles_and_never_passes_ten_seconds() {
    let b = Backoff::default();
    let secs: Vec<u64> = (0..6).map(|n| b.delay(n).as_secs()).collect();
    assert_eq!(secs, [1, 2, 4, 8, 10, 10]);
    assert_eq!(b.delay(40), Duration::from_secs(10));
    assert_eq!(b.delay(u32::MAX), Duration::from_secs(10));
}

#[test]
fn a_fixture_root_gets_no_daemon_configuration() {
    let exe = Path::new("/Applications/Notchling.app/Contents/MacOS/notchling-app");
    assert!(config_for(&DataRoot::fixture(Path::new("/f")), Some(exe)).is_none());
}

#[test]
fn the_real_root_names_the_socket_in_its_data_folder_and_the_binary_beside_the_app() {
    let root = real_root(Path::new("/data"));
    let exe = Path::new("/Applications/Notchling.app/Contents/MacOS/notchling-app");
    let config = config_for(&root, Some(exe)).expect("a configuration");
    assert_eq!(config.socket, Path::new("/data").join(SOCKET_NAME));
    assert!(config.start.is_some());
    assert_eq!(config.backoff, Backoff::default());
    assert!(config_for(&root, None)
        .expect("a configuration")
        .start
        .is_none());
}

#[test]
fn a_pushed_reload_change_reaches_the_view_and_an_older_one_is_dropped() {
    let source = SessionSource::files();
    let before = source.generation();
    let push = |rev: u64, phase: &str| Event {
        event: topics::RELOAD_CHANGED.to_string(),
        data: serde_json::json!({"id": "s1", "rev": rev, "task": {"phase": phase, "step": "restarting"}}),
    };
    source.shared.apply(push(7, "working"));
    assert!(source.generation() > before);
    assert!(source.view().reloads.live("s1"));
    let now = source.generation();
    source.shared.apply(push(6, "cancelled"));
    assert_eq!(source.generation(), now);
    source.absorb_reload("s1", &serde_json::json!({"rev": 8, "task": null}));
    assert!(source.reloads().task("s1").is_none());
}

#[test]
fn an_agent_asking_for_the_inbox_is_taken_once() {
    let source = SessionSource::files();
    assert!(!source.take_inbox_asked());
    source.shared.apply(Event {
        event: topics::INBOX_OPEN.to_string(),
        data: serde_json::json!({}),
    });
    assert!(source.take_inbox_asked());
    assert!(!source.take_inbox_asked());
}

#[test]
fn a_gate_answer_on_the_stream_lands_in_the_view() {
    let source = SessionSource::files();
    let before = source.generation();
    let gate = || Event {
        event: topics::CHECKS_GATE.to_string(),
        data: serde_json::json!({"session": "s1", "project": "/p", "verdict": "block", "reason": "Checks failed: test", "attempt": 1}),
    };
    source.shared.apply(gate());
    assert!(source.generation() > before);
    let view = source.view();
    let row = view.gates.get("s1").unwrap();
    assert_eq!(row.attempt, 1);
    assert!(row.failed());
    let now = source.generation();
    source.shared.apply(gate());
    assert_eq!(source.generation(), now);
}

#[test]
fn a_lost_link_keeps_the_last_reload_feed_until_a_fresh_one_replaces_it() {
    let source = SessionSource::files();
    source.shared.apply(Event {
        event: topics::RELOAD_CHANGED.to_string(),
        data: serde_json::json!({"id": "s1", "rev": 7, "task": {"phase": "working", "step": "restarting"}}),
    });
    source.shared.lose_link(Link::Down);
    assert_eq!(source.view().link, Link::Down);
    assert!(source.reloads().live("s1"));
    source.shared.reseed_reloads(ReloadFeed::seed(
        &serde_json::json!({"boot": "b2", "tasks": []}),
    ));
    assert!(!source.reloads().live("s1"));
    assert_eq!(source.reloads().boot, "b2");
}

#[test]
fn a_fixture_source_reads_files_and_says_nothing_about_a_daemon() {
    let source = SessionSource::for_run(
        Some(&DataRoot::fixture(Path::new("/f"))),
        Some(Path::new("/x/target/debug/notchling-app")),
    );
    let view = source.view();
    assert_eq!(view.link, Link::Files);
    assert!(view.agents.is_none() && !view.daemon_down());
    let none = SessionSource::for_run(None, None);
    assert_eq!(none.view().link, Link::Files);
}

#[cfg(unix)]
#[test]
fn with_no_socket_it_falls_back_says_so_and_starts_the_daemon_only_once() {
    let scratch = Scratch::new("ss-none");
    let calls = Arc::new(AtomicUsize::new(0));
    let source = SessionSource::start(SourceConfig {
        socket: scratch.path().join(SOCKET_NAME),
        start: Some(failing_starter(&calls)),
        backoff: quick(),
        version: "test".into(),
        check_server: true,
    });
    let view = wait_for(&source, "the fallback", View::daemon_down);
    assert!(view.agents.is_none(), "files are read instead");
    std::thread::sleep(Duration::from_millis(400));
    assert!(source.view().daemon_down());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn without_a_starter_nothing_is_started_and_the_source_still_retries() {
    let scratch = Scratch::new("ss-nostart");
    let source = SessionSource::start(SourceConfig {
        socket: scratch.path().join(SOCKET_NAME),
        start: None,
        backoff: quick(),
        version: "test".into(),
        check_server: true,
    });
    wait_for(&source, "the fallback", View::daemon_down);
    assert!(!scratch.path().join(SOCKET_NAME).exists());
}

#[test]
fn the_ui_side_never_waits_on_the_socket() {
    let scratch = Scratch::new("ss-fast");
    let slow: Starter = Arc::new(|_| {
        std::thread::sleep(Duration::from_millis(800));
        Err(ClientError::Timeout)
    });
    let began = Instant::now();
    let source = SessionSource::start(SourceConfig {
        socket: scratch.path().join(SOCKET_NAME),
        start: Some(slow),
        backoff: quick(),
        version: "test".into(),
        check_server: true,
    });
    let view = source.view();
    assert!(began.elapsed() < Duration::from_millis(300));
    assert_eq!(view.link, Link::Connecting, "no note while still trying");
    assert!(!view.daemon_down());
}

#[cfg(unix)]
mod over_a_socket {
    use super::*;
    use notchling_local_api::{
        Allowlist, ApiError, Caller, Handler, Limits, OpSpec, Server, ServerConfig, ServerHandle,
    };
    use serde_json::Value;
    use std::thread::JoinHandle;

    type Running = (ServerHandle, JoinHandle<std::io::Result<()>>);

    struct Fake {
        list: Arc<Mutex<Value>>,
    }

    impl Handler for Fake {
        fn spec(&self, op: &str) -> Option<OpSpec> {
            (op == "sessions.list").then_some(OpSpec::AGENT_READ)
        }

        fn call(&self, _: &Caller, _: &str, _: &Value) -> Result<Value, ApiError> {
            Ok(self.list.lock().unwrap_or_else(|e| e.into_inner()).clone())
        }

        fn topics(&self) -> &[&str] {
            &["sessions"]
        }
    }

    fn list_of(names: &[&str]) -> Arc<Mutex<Value>> {
        let agents: Vec<Agent> = names.iter().map(|n| agent(n)).collect();
        Arc::new(Mutex::new(serde_json::to_value(agents).expect("rows")))
    }

    fn serve(socket: &Path, list: &Arc<Mutex<Value>>) -> Running {
        let server = Server::bind(
            ServerConfig {
                socket: socket.to_path_buf(),
                allowlist: Allowlist::empty(),
                events: None,
                version: "test".into(),
                limits: Limits::default(),
            },
            Arc::new(Fake { list: list.clone() }),
        )
        .expect("bind");
        server.spawn().expect("serve")
    }

    fn stop((handle, thread): Running) {
        handle.shutdown();
        thread.join().expect("server thread").expect("server ended");
    }

    fn config(socket: &Path, start: Option<Starter>) -> SourceConfig {
        SourceConfig {
            socket: socket.to_path_buf(),
            start,
            backoff: quick(),
            version: "test".into(),
            check_server: false,
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_leftover_daemon_gets_one_try_per_app_start_and_then_a_successor() {
        use crate::leftover::{Holder, Replaced};
        use crate::session_source::Replacement;

        let scratch = Scratch::new("ss-leftover");
        let socket = scratch.path().join(SOCKET_NAME);
        let running = serve(&socket, &list_of(&["from-a-stranger"]));
        let asked = Arc::new(Mutex::new(Vec::<bool>::new()));
        let successors = Arc::new(Mutex::new(Vec::<u32>::new()));
        let stop_asked = asked.clone();
        let started = successors.clone();
        let replacement = Replacement {
            stop: Arc::new(move |_, may_signal| {
                stop_asked.lock().unwrap().push(may_signal);
                if may_signal {
                    Replaced::Stopped(7)
                } else {
                    Replaced::Left(Holder::Unnamed { pid: 7 })
                }
            }),
            start: Arc::new(move |_, pid| {
                started.lock().unwrap().push(pid);
                Ok(notchling_local_api::Started::Spawned)
            }),
        };
        let source = SessionSource::start_replacing(
            SourceConfig {
                check_server: true,
                ..config(&socket, None)
            },
            Some(replacement),
        );
        let view = wait_for(&source, "who holds the socket", |v| {
            v.holder_words().is_some() && asked.lock().unwrap().len() >= 3
        });
        assert_eq!(view.link, Link::Untrusted);
        assert!(view.holder_words().unwrap().contains('7'));
        let asked = asked.lock().unwrap().clone();
        assert_eq!(asked.iter().filter(|may| **may).count(), 1, "{asked:?}");
        assert_eq!(*successors.lock().unwrap(), [7]);
        stop(running);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_daemon_that_stops_late_is_still_handed_to_its_successor() {
        use crate::leftover::{Holder, Replaced};
        use crate::session_source::Replacement;

        let scratch = Scratch::new("ss-late");
        let socket = scratch.path().join(SOCKET_NAME);
        let running = serve(&socket, &list_of(&["from-a-stranger"]));
        let gone = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let successors = Arc::new(Mutex::new(Vec::<u32>::new()));
        let (seen_gone, started) = (gone.clone(), successors.clone());
        let replacement = Replacement {
            stop: Arc::new(
                move |_, may_signal| match seen_gone.load(Ordering::SeqCst) {
                    true => Replaced::Nobody,
                    false if may_signal => Replaced::Stuck(Holder::Stuck { pid: 7 }),
                    false => Replaced::Left(Holder::Unnamed { pid: 7 }),
                },
            ),
            start: Arc::new(move |_, pid| {
                started.lock().unwrap().push(pid);
                Ok(notchling_local_api::Started::Spawned)
            }),
        };
        let source = SessionSource::start_replacing(
            SourceConfig {
                check_server: true,
                ..config(&socket, None)
            },
            Some(replacement),
        );
        wait_for(&source, "the stuck daemon", |v| v.holder_words().is_some());
        assert_eq!(*successors.lock().unwrap(), [0u32; 0]);
        gone.store(true, Ordering::SeqCst);
        wait_for(&source, "its successor", |_| {
            !successors.lock().unwrap().is_empty()
        });
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(*successors.lock().unwrap(), [7]);
        stop(running);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_socket_served_by_something_else_is_not_talked_to_and_says_so() {
        let scratch = Scratch::new("ss-untrusted");
        let socket = scratch.path().join(SOCKET_NAME);
        let running = serve(&socket, &list_of(&["from-a-stranger"]));
        let calls = Arc::new(AtomicUsize::new(0));
        let source = SessionSource::start(SourceConfig {
            check_server: true,
            ..config(&socket, Some(failing_starter(&calls)))
        });
        let view = wait_for(&source, "the untrusted note", |v| v.link == Link::Untrusted);
        assert!(view.agents.is_none(), "files are read instead");
        assert_eq!(view.note(), Some(DAEMON_UNTRUSTED_NOTE));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(running.0.status().clients, Default::default());
        stop(running);
    }

    #[test]
    fn it_lists_then_follows_sessions_changed() {
        let scratch = Scratch::new("ss-follow");
        let socket = scratch.path().join(SOCKET_NAME);
        let running = serve(&socket, &list_of(&["a", "b"]));
        let source = SessionSource::start(config(&socket, None));

        let view = wait_for(&source, "the first list", |v| v.link == Link::Daemon);
        assert_eq!(ids(&view), ["a", "b"]);
        assert!(!view.daemon_down());

        let before = source.generation();
        let next = serde_json::to_value(vec![agent("c")]).expect("rows");
        running.0.publish("sessions", "sessions.changed", &next);
        let view = wait_for(&source, "the change", |v| ids(v) == ["c"]);
        assert!(view.generation > before);
        stop(running);
    }

    struct ShellFake {
        asked: Arc<Mutex<Vec<Value>>>,
    }

    fn shell_agent(id: &str) -> Agent {
        Agent {
            command: Some("make".into()),
            host: "Shell".into(),
            ..agent(id)
        }
    }

    impl Handler for ShellFake {
        fn spec(&self, op: &str) -> Option<OpSpec> {
            (op == "sessions.list").then_some(OpSpec::AGENT_READ)
        }

        fn call(&self, _: &Caller, _: &str, args: &Value) -> Result<Value, ApiError> {
            self.asked
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(args.clone());
            let mut rows = vec![agent("a")];
            let asked = args.get("remote").and_then(Value::as_array);
            if asked.is_some_and(|kinds| kinds.contains(&Value::from("shell"))) {
                rows.push(shell_agent("00000000000000a1/shell:j1"));
            }
            if asked.is_some_and(|kinds| kinds.contains(&Value::from("codex"))) {
                rows.push(agent("00000000000000a1/codex:c1"));
            }
            Ok(serde_json::to_value(rows).expect("rows"))
        }

        fn topics(&self) -> &[&str] {
            &["sessions"]
        }
    }

    #[test]
    fn remote_shell_rows_are_asked_for_kept_apart_and_followed() {
        let scratch = Scratch::new("ss-shell");
        let socket = scratch.path().join(SOCKET_NAME);
        let asked = Arc::new(Mutex::new(Vec::new()));
        let server = Server::bind(
            ServerConfig {
                socket: socket.clone(),
                allowlist: Allowlist::empty(),
                events: None,
                version: "test".into(),
                limits: Limits::default(),
            },
            Arc::new(ShellFake {
                asked: asked.clone(),
            }),
        )
        .expect("bind");
        let running = server.spawn().expect("serve");
        let source = SessionSource::start(config(&socket, None));
        let view = wait_for(&source, "the list", |v| v.link == Link::Daemon);
        assert_eq!(ids(&view), ["a"], "the notch's rows stay as they were");
        let shells: Vec<_> = view.shells.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(shells, ["00000000000000a1/shell:j1"]);
        let remote_codex: Vec<_> = view.remote_codex.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(remote_codex, ["00000000000000a1/codex:c1"]);
        assert_eq!(
            asked.lock().unwrap()[0],
            serde_json::json!({"remote": ["shell", "codex"]})
        );
        let next =
            serde_json::to_value(vec![shell_agent("00000000000000a1/shell:j2")]).expect("rows");
        running
            .0
            .publish("sessions", "sessions.remote.shell", &next);
        let view = wait_for(&source, "the shell change", |v| {
            v.shells.iter().any(|a| a.id == "00000000000000a1/shell:j2")
        });
        assert_eq!(view.shells.len(), 1);
        assert_eq!(ids(&view), ["a"]);
        running
            .0
            .publish("sessions", "sessions.remote.shell", &serde_json::json!([]));
        wait_for(&source, "the shells gone", |v| v.shells.is_empty());
        let moved = serde_json::to_value(vec![
            agent("00000000000000a1/codex:c2"),
            agent("codex:local"),
        ])
        .expect("rows");
        running
            .0
            .publish("sessions", "sessions.remote.codex", &moved);
        let view = wait_for(&source, "the Codex change", |v| {
            v.remote_codex
                .iter()
                .any(|a| a.id == "00000000000000a1/codex:c2")
        });
        assert_eq!(
            view.remote_codex.len(),
            1,
            "a local row is not another machine's"
        );
        assert_eq!(ids(&view), ["a"]);
        running
            .0
            .publish("sessions", "sessions.remote.codex", &serde_json::json!([]));
        wait_for(&source, "the Codex rows gone", |v| {
            v.remote_codex.is_empty()
        });
        stop(running);
    }

    struct CatalogFake {
        list: Value,
        models: Arc<Mutex<Value>>,
        gets: Arc<AtomicUsize>,
    }

    impl Handler for CatalogFake {
        fn spec(&self, op: &str) -> Option<OpSpec> {
            matches!(op, "sessions.list" | "catalog.get").then_some(OpSpec::AGENT_READ)
        }

        fn call(&self, _: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
            Ok(match op {
                "catalog.get" => {
                    self.gets.fetch_add(1, Ordering::SeqCst);
                    let tool = args["tool"].as_str().unwrap_or("claude");
                    let models = if tool == "claude" {
                        self.models
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .clone()
                    } else {
                        serde_json::json!([])
                    };
                    serde_json::json!({"tool": tool, "models": models, "fetchedAt": 1.0})
                }
                _ => self.list.clone(),
            })
        }

        fn topics(&self) -> &[&str] {
            &["sessions", "tools"]
        }
    }

    #[test]
    fn it_asks_for_the_claude_catalog_at_start_and_again_on_catalog_changed() {
        use notchling_engine::catalog::{Catalog, Tool};
        let built_in = Catalog::built_in().models(Tool::Claude, &[]);
        let scratch = Scratch::new("ss-catalog");
        let socket = scratch.path().join(SOCKET_NAME);
        let gets = Arc::new(AtomicUsize::new(0));
        let models = Arc::new(Mutex::new(
            serde_json::to_value(&built_in[..2]).expect("models"),
        ));
        let server = Server::bind(
            ServerConfig {
                socket: socket.clone(),
                allowlist: Allowlist::empty(),
                events: None,
                version: "test".into(),
                limits: Limits::default(),
            },
            Arc::new(CatalogFake {
                list: serde_json::to_value(vec![agent("a")]).expect("rows"),
                models: models.clone(),
                gets: gets.clone(),
            }),
        )
        .expect("bind");
        let running = server.spawn().expect("serve");
        let source = SessionSource::start(config(&socket, None));
        assert!(
            source.catalog(Tool::Claude).is_empty(),
            "nothing before it answers"
        );

        let end = Instant::now() + Duration::from_secs(10);
        while source.catalog(Tool::Claude).len() != 2 {
            assert!(Instant::now() < end, "waited for the first catalog");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(source.catalog(Tool::Claude), built_in[..2]);

        *models.lock().unwrap_or_else(|e| e.into_inner()) =
            serde_json::to_value(&built_in[..3]).expect("models");
        running.0.publish(
            "tools",
            "catalog.changed",
            &serde_json::json!({"tool": "claude"}),
        );
        while source.catalog(Tool::Claude).len() != 3 {
            assert!(Instant::now() < end, "waited for the changed catalog");
            std::thread::sleep(Duration::from_millis(10));
        }
        let asked_at = gets.load(Ordering::SeqCst);
        let rows = source.generation();
        *models.lock().unwrap_or_else(|e| e.into_inner()) =
            serde_json::to_value(&built_in[..4]).expect("models");
        let catalog_before = source.catalog_generation();
        source.ask_catalog();
        while source.catalog(Tool::Claude).len() != 4 {
            assert!(Instant::now() < end, "waited for the asked catalog");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(gets.load(Ordering::SeqCst) > asked_at);
        assert!(source.catalog_generation() > catalog_before);
        assert_eq!(source.generation(), rows, "the conversation isn't reloaded");
        assert!(source.catalog(Tool::Codex).is_empty());
        stop(running);
    }

    #[test]
    fn a_daemon_that_goes_away_falls_back_and_a_new_one_is_picked_up() {
        let scratch = Scratch::new("ss-redo");
        let socket = scratch.path().join(SOCKET_NAME);
        let first = serve(&socket, &list_of(&["a"]));
        let source = SessionSource::start(config(&socket, None));
        wait_for(&source, "the daemon", |v| ids(v) == ["a"]);

        stop(first);
        let down = wait_for(&source, "the fallback", View::daemon_down);
        assert!(down.agents.is_none());

        let second = serve(&socket, &list_of(&["b", "c"]));
        let up = wait_for(&source, "the new daemon", |v| v.link == Link::Daemon);
        assert_eq!(ids(&up), ["b", "c"]);
        let daemon = source.daemon().map(|(pid, _)| pid);
        assert_eq!(daemon, Some(std::process::id()));
        stop(second);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_good_connection_forgets_the_daemon_that_did_not_stop() {
        use crate::leftover::{Holder, Replaced};
        use crate::session_source::{Replacement, Takeover};
        for connected in [false, true] {
            let successors = Arc::new(Mutex::new(Vec::new()));
            let started = successors.clone();
            let mut successor = Takeover {
                replacement: Some(Replacement {
                    stop: Arc::new(|_, may_signal| match may_signal {
                        true => Replaced::Stuck(Holder::Stuck { pid: 7 }),
                        false => Replaced::Nobody,
                    }),
                    start: Arc::new(move |_, pid| {
                        started.lock().unwrap().push(pid);
                        Ok(notchling_local_api::Started::Spawned)
                    }),
                }),
                tried: false,
                late: None,
            };
            let source = SessionSource::files();
            let socket = std::path::Path::new("/nowhere");
            assert!(!successor.untrusted(socket, &source.shared));
            if connected {
                successor.connected();
            }
            successor.before_connect(socket);
            let expected: &[u32] = if connected { &[] } else { &[7] };
            assert_eq!(*successors.lock().unwrap(), expected);
        }
    }

    #[test]
    fn a_missing_daemon_is_started_once_and_then_used() {
        let scratch = Scratch::new("ss-spawn");
        let socket = scratch.path().join(SOCKET_NAME);
        let calls = Arc::new(AtomicUsize::new(0));
        let started: Arc<Mutex<Option<Running>>> = Arc::new(Mutex::new(None));
        let starter: Starter = {
            let (calls, started) = (calls.clone(), started.clone());
            Arc::new(move |socket| {
                calls.fetch_add(1, Ordering::SeqCst);
                *started.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some(serve(socket, &list_of(&["from-the-new-daemon"])));
                Ok(Started::Spawned)
            })
        };
        let source = SessionSource::start(config(&socket, Some(starter)));
        let view = wait_for(&source, "the started daemon", |v| v.link == Link::Daemon);
        assert_eq!(ids(&view), ["from-the-new-daemon"]);
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        let running = started.lock().unwrap_or_else(|e| e.into_inner()).take();
        stop(running.expect("the started daemon"));
        wait_for(&source, "the fallback", View::daemon_down);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn dropping_the_source_ends_its_connection() {
        let scratch = Scratch::new("ss-drop");
        let socket = scratch.path().join(SOCKET_NAME);
        let running = serve(&socket, &list_of(&["a"]));
        let source = SessionSource::start(config(&socket, None));
        wait_for(&source, "the daemon", |v| v.link == Link::Daemon);
        assert_eq!(running.0.connections(), 1);
        drop(source);
        let end = Instant::now() + Duration::from_secs(5);
        while running.0.connections() > 0 {
            assert!(Instant::now() < end, "the client stayed connected");
            std::thread::sleep(Duration::from_millis(20));
        }
        stop(running);
    }
}

#[cfg(unix)]
#[test]
fn only_another_machines_shell_rows_are_split_off() {
    let shell = |id: &str, command: Option<&str>| Agent {
        id: id.into(),
        command: command.map(Into::into),
        ..agent(id)
    };
    let rows = vec![
        shell("00000000000000a1/shell:j1", Some("make")),
        shell("00000000000000a1/s1", None),
        shell("shell:local", Some("make")),
        shell("00000000000000a1/agy:a", Some("x")),
        shell("00000000000000a1/codex:c1", None),
        shell("codex:local", None),
    ];
    let (rest, shells, codex) = split_remote(rows);
    let ids = |rows: &[Agent]| rows.iter().map(|a| a.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&shells), ["00000000000000a1/shell:j1"]);
    assert_eq!(ids(&codex), ["00000000000000a1/codex:c1"]);
    assert_eq!(
        ids(&rest),
        [
            "00000000000000a1/s1",
            "shell:local",
            "00000000000000a1/agy:a",
            "codex:local"
        ]
    );
}
