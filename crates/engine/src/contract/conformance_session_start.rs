use std::cell::RefCell;

use serde_json::{json, Value};

use super::conformance::Checked;
use super::session_start::{
    misfit, of, Models, Part, Start, StartError, StartHost, Started, Starter, Takes,
};
use super::Tool;

const FOLDER: &str = "/work/demo";
const MESSAGE: &str = "fix the build, then run the tests";

struct FakeHost {
    calls: RefCell<Vec<(String, Value)>>,
    refuses: bool,
}

impl FakeHost {
    fn new(refuses: bool) -> FakeHost {
        FakeHost {
            calls: RefCell::new(Vec::new()),
            refuses,
        }
    }

    fn started(&self) -> Vec<Value> {
        let calls = self.calls.borrow();
        let real = calls
            .iter()
            .filter(|(_, args)| args["check"] != json!(true));
        real.map(|(_, args)| args.clone()).collect()
    }

    fn delivered(&self) -> usize {
        let calls = self.started();
        calls.iter().filter(|args| args["text"] == MESSAGE).count()
    }
}

impl StartHost for FakeHost {
    fn run(&self, op: &str, args: &Value) -> Result<Value, StartError> {
        self.calls.borrow_mut().push((op.to_string(), args.clone()));
        if self.refuses {
            return Err(StartError::Host(json!({"message": "refused"})));
        }
        let id = match (op, args["tool"].as_str()) {
            ("codex.send", _) => "codex:019a5c3e-aaaa-7bbb-8ccc-000000000001",
            ("agy.send", _) => "agy:d67413c2-a0f3-4381-8a8e-e98b541d6d76",
            (_, Some(_)) => "notchling:5a1b0001-0000-4000-8000-000000000001",
            _ => return Ok(json!({"jobId": "6ce4c19c"})),
        };
        Ok(json!({"id": id, "session": id}))
    }
}

fn whole(starter: &dyn Starter) -> Start {
    let given = |part: Part, value: &str| {
        (!matches!(starter.takes(part), Takes::No(_))).then(|| value.to_string())
    };
    Start {
        folder: FOLDER.to_string(),
        message: given(Part::Message, MESSAGE),
        model: given(Part::Model, "model-1"),
        effort: given(Part::Effort, "high"),
        mode: given(Part::Mode, "plan"),
        endpoint: given(Part::Endpoint, "gpu"),
        terminal: false,
        account: given(Part::Account, "acct-0123456789abcdef"),
        trusts: false,
    }
}

fn carries(calls: &[Value], value: &str) -> bool {
    calls.iter().any(|args| args.to_string().contains(value))
}

pub fn check(tool: Tool) -> Checked {
    let (name, starter) = (tool.name(), of(tool));
    let start = whole(starter);
    assert_eq!(
        misfit(starter, &start),
        None,
        "{name}: refuses what it takes"
    );
    assert!(
        start.message.is_some(),
        "{name}: an agent can't give the session its first message"
    );
    for part in Part::ALL {
        let mut less = start.clone();
        match part {
            Part::Message => less.message = None,
            Part::Model => less.model = None,
            Part::Effort => less.effort = None,
            Part::Mode => less.mode = None,
            Part::Endpoint => less.endpoint = None,
            Part::Terminal => less.terminal = false,
            Part::Account => less.account = None,
        }
        let needed = matches!(starter.takes(part), Takes::Needs(_));
        assert_eq!(
            misfit(starter, &less).is_some(),
            needed,
            "{name}: a start without {}",
            part.key()
        );
    }

    let asked = FakeHost::new(false);
    assert!(starter.check(&start, &asked).is_ok(), "{name}: check");
    assert_eq!(asked.started(), Vec::<Value>::new(), "{name}: asking acts");

    let host = FakeHost::new(false);
    let started = starter.start(&start, &host);
    assert!(started.is_ok(), "{name}: {started:?}");
    let Ok(Started {
        session: Some(id),
        message_queued,
    }) = started
    else {
        return Checked::NotWritten;
    };
    assert_eq!(Tool::of_session(&id), Some(tool), "{name}: {id}");
    assert!(message_queued, "{name}");
    assert_eq!(host.delivered(), 1, "{name}: the first message goes once");
    let calls = host.started();
    let parts = [
        &start.model,
        &start.effort,
        &start.mode,
        &start.endpoint,
        &start.account,
    ];
    for value in parts.into_iter().flatten().chain([&start.folder]) {
        assert!(carries(&calls, value), "{name}: {value} is lost");
    }
    if starter.models() == Models::OfEndpoint {
        assert!(start.endpoint.is_some(), "{name}: names no endpoint");
    }

    let refusing = FakeHost::new(true);
    assert!(starter.start(&start, &refusing).is_err(), "{name}");
    assert_eq!(refusing.started().len(), 1, "{name}: goes on after a no");
    Checked::Passed
}
