use super::*;
use notchling_engine::machines::runner::CommandResult;
use std::sync::Mutex;

#[derive(Default)]
struct Gone(Mutex<Vec<Vec<String>>>);

impl Runner for Gone {
    fn run(&self, call: &Call) -> CommandResult {
        self.0.lock().unwrap().push(call.argv.clone());
        match call.argv.get(1).map(String::as_str) {
            Some("-0") => CommandResult::new(1, "", "no such process"),
            _ => CommandResult::ok(""),
        }
    }
}

fn sample(app: Option<u32>, daemon: Option<u32>) -> SwapPlan {
    let root = std::env::temp_dir().join("nl-update-helper");
    let installed = root.join("Applications").join("Notchling.app");
    let staged = root.join("updates").join("2.10.0").join("Notchling.app");
    swap::plan("2.9.0", "2.10.0", &installed, &staged, None).stopping(app, daemon)
}

#[test]
fn the_stop_list_is_only_the_app_and_daemon_of_this_install() {
    assert_eq!(stop_list(&sample(Some(111), Some(222))), vec![111, 222]);
    assert_eq!(stop_list(&sample(None, Some(222))), vec![222]);
    assert_eq!(stop_list(&sample(Some(1), Some(0))), Vec::<u32>::new());
}

#[test]
fn stopping_signals_only_those_pids_and_never_by_name() {
    let runner = Arc::new(Gone::default());
    let plan = sample(Some(111), Some(222));
    let host = LiveHost::with_runner(runner.clone(), None, &plan);
    host.stop_app().unwrap();
    host.stop_daemon().unwrap();
    let calls = runner.0.lock().unwrap().clone();
    let want = vec![
        kill_argv("-TERM", 111),
        kill_argv("-0", 111),
        kill_argv("-TERM", 222),
        kill_argv("-0", 222),
    ];
    assert_eq!(calls, want);
    assert!(calls.iter().all(|argv| argv[0] == KILL));
}

#[test]
fn a_plan_without_pids_stops_nothing() {
    let runner = Arc::new(Gone::default());
    let plan = sample(None, None);
    let host = LiveHost::with_runner(runner.clone(), None, &plan);
    host.stop_app().unwrap();
    host.stop_daemon().unwrap();
    assert!(runner.0.lock().unwrap().is_empty());
}
