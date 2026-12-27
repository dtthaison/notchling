use super::*;
use crate::acting_ops::ActingOps;
use crate::acting_ops_tests::{sessions, setup_in, PROMPT};
use crate::outbox_ops::Owner;
use crate::outbox_runners::{link_notchling, Back, Hosted, NotchlingCourier};
use crate::outbox_testkit::rig;
use notchling_engine::contract::{Capability, Kind, Registry, Tool as ContractTool};
use notchling_engine::outbox::Tool as RowTool;
use notchling_engine::tools::notchling_agent::{Delivery as Handoff, Route};
use notchling_engine::transcript::agent::landed::Landed;
use notchling_local_api::ApiError;
use std::sync::atomic::AtomicUsize;

const BEING_SENT: &str = "It's being sent.";

struct Driven {
    outbox: Arc<OutboxOps>,
    acting: Arc<ActingOps>,
    id: String,
    holds: bool,
    pass: Box<dyn Fn(&str)>,
    reached: Box<dyn Fn() -> usize>,
}

#[derive(Default)]
struct Host {
    prompts: AtomicUsize,
}

impl Hosted for Host {
    fn known(&self, _id: &str) -> bool {
        true
    }

    fn working(&self, _id: &str) -> bool {
        false
    }

    fn open(&self, _id: &str) -> bool {
        true
    }

    fn answers(&self, _id: &str) -> bool {
        true
    }

    fn prompt(
        &self,
        _id: &str,
        _text: &str,
        _outbox: &str,
        _delivery: Handoff,
    ) -> Result<Route, ApiError> {
        self.prompts.fetch_add(1, Ordering::SeqCst);
        Ok(Route::Prompt)
    }

    fn take_back(&self, _id: &str, _outbox: &str) -> Result<Back, ApiError> {
        Ok(Back::Absent)
    }

    fn landed(&self, _id: &str, _outbox: &str) -> Landed {
        Landed::No
    }
}

fn daemon_for(outbox: &Arc<OutboxOps>) -> Arc<ActingOps> {
    let none = std::env::temp_dir().join("nl-take-back-none");
    let roots = Roots {
        main_dir: none.join("claude"),
        lanes_file: none.join("lanes.json"),
    };
    let acting = Arc::new(setup_in(true, PROMPT, sessions(), roots, None).ops);
    acting.attach_outbox(outbox.clone());
    acting
}

fn through(b: Bench, id: String, reached: Box<dyn Fn() -> usize>) -> Driven {
    let outbox = b.outbox.clone();
    let acting = daemon_for(&outbox);
    let pass = move |session: &str| {
        b.postmen.postman(session).pass(b.at(T0));
    };
    Driven {
        outbox,
        acting,
        id,
        holds: true,
        pass: Box::new(pass),
        reached,
    }
}

fn driven(tool: ContractTool) -> Driven {
    match tool {
        ContractTool::Claude => {
            let r = rig();
            let outbox = r.ops.clone();
            let acting = r.acting.clone();
            let attached = r.attached.clone();
            let writes = r.writes.clone();
            Driven {
                outbox,
                acting,
                id: "job-idle".to_string(),
                holds: false,
                pass: Box::new(move |session| {
                    r.postmen.postman(session).pass(r.at(T0));
                }),
                reached: Box::new(move || {
                    attached.lock().unwrap().len() + writes.lock().unwrap().len()
                }),
            }
        }
        ContractTool::Codex => {
            let c = codex("back-conformance");
            c.s.spawner.push(FakeRun::ok(&[TURN_STARTED, DONE]));
            let spawner = c.s.spawner.clone();
            let id = c.id.clone();
            let CodexBench { s, b, .. } = c;
            let reached = move || {
                s.idle();
                spawner.specs().len()
            };
            through(b, id, Box::new(reached))
        }
        ContractTool::Antigravity => {
            let AgyBench { rig, b, .. } = agy();
            let process = rig.loaded();
            let reached = move || {
                let _kept = &rig;
                process.requests("session/prompt").len()
            };
            through(b, ROW.to_string(), Box::new(reached))
        }
        ContractTool::Notchling => {
            let host = Arc::new(Host::default());
            let hosted: Arc<dyn Hosted> = host.clone();
            let mut b = bench(
                Arc::new(Acting::in_memory(true)),
                Arc::new(FakeRoom::default()),
                None,
                None,
            );
            link_notchling(&b.outbox, &hosted);
            let ticks = b.clock.clone();
            b.postmen = Postmen::build(
                b.outbox.clone(),
                Couriers {
                    claude: Arc::new(Refuse),
                    codex: Arc::new(Refuse),
                    antigravity: Arc::new(Refuse),
                    notchling: Arc::new(NotchlingCourier::new(hosted.clone())),
                },
                b.verifier.clone(),
                Arc::new(Acting::in_memory(true)),
                Arc::new(move || ticks.load(Ordering::SeqCst)),
            );
            let reached = move || {
                let _kept = &hosted;
                host.prompts.load(Ordering::SeqCst)
            };
            through(b, "notchling:5a1b0001".to_string(), Box::new(reached))
        }
    }
}

fn take_back(d: &Driven) -> Result<Value, ApiError> {
    d.acting
        .call(&app(), ops::SESSION_TAKE_BACK, &json!({"id": d.id}))
}

fn send(d: &Driven, text: &str) -> Row {
    d.outbox
        .send(&SendArgs {
            id: d.id.clone(),
            text: text.into(),
            clear_box: false,
            options: None,
            via: Via::Chat,
        })
        .unwrap()
}

#[test]
fn every_tool_that_declares_take_back_does_it_through_the_daemon() {
    for tool in ContractTool::PROVIDERS {
        let support = Registry::standard().support(tool, Capability::TurnTakeBack);
        if !matches!(support.kind(), Kind::Native | Kind::Fallback) {
            continue;
        }
        let name = tool.name();
        let d = driven(tool);
        let row_tool = RowTool::parse(name).expect("a tool with an outbox row");
        assert_eq!(row_tool.holds_until_start(), d.holds, "{name}");

        let row = send(&d, "one");
        assert_eq!(take_back(&d).unwrap(), json!({"taken": true}), "{name}");
        assert_eq!(d.outbox.store().get(&row.id).unwrap(), None, "{name}");
        (d.pass)(&row.session);
        assert_eq!((d.reached)(), 0, "{name}: nothing goes out");

        let row = send(&d, "two");
        d.outbox.store().take(&row.id, T0).unwrap().unwrap();
        let refused = take_back(&d).unwrap_err().message;
        assert_eq!(refused, BEING_SENT, "{name}");
        assert!(d.outbox.store().get(&row.id).unwrap().is_some(), "{name}");
        d.outbox.store().delete(&row.id).unwrap();

        let row = send(&d, "three");
        if d.holds {
            let claim = d.outbox.claim(&row.id, Owner::TakeBack).expect("free");
            (d.pass)(&row.session);
            assert_eq!((d.reached)(), 0, "{name}: claimed rows stay");
            drop(claim);
        }
        (d.pass)(&row.session);
        assert!((d.reached)() > 0, "{name}: the drive can deliver");
    }
}
