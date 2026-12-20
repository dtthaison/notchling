use super::*;
use notchling_engine::machines::runner::CommandResult;
use std::sync::Mutex;

#[derive(Default)]
struct Gone {
    calls: Mutex<Vec<Vec<String>>>,
    listing: String,
    term_fails: bool,
    alive: bool,
    restarted: bool,
}

const STARTED: &str = "Fri Dec 18 10:00:00 2026";
const LATER: &str = "Fri Dec 18 11:00:00 2026";

impl Runner for Gone {
    fn run(&self, call: &Call) -> CommandResult {
        self.calls.lock().unwrap().push(call.argv.clone());
        if call.argv[0] == PS && call.argv[1] == "-o" {
            let when = if self.restarted { LATER } else { STARTED };
            return CommandResult::ok(&format!("{when}\n"));
        }
        if call.argv[0] == PS {
            return CommandResult::ok(&self.listing);
        }
        match call.argv.get(1).map(String::as_str) {
            Some("-0") if self.alive => CommandResult::ok(""),
            Some("-0") => CommandResult::new(1, "", "no such process"),
            Some("-TERM") if self.term_fails => CommandResult::new(1, "", "not permitted"),
            _ => CommandResult::ok(""),
        }
    }
}

fn root() -> PathBuf {
    std::env::temp_dir().join("nl-update-helper")
}

fn sample(app: Option<u32>, daemon: Option<u32>) -> SwapPlan {
    let installed = root().join("Applications").join("Notchling.app");
    let staged = root().join("updates").join("2.10.0").join("Notchling.app");
    let started = Some(STARTED.to_string());
    swap::plan("2.9.0", "2.10.0", &installed, &staged, None)
        .stopping(app, daemon)
        .started(started.clone(), started)
}

fn listing(plan: &SwapPlan) -> String {
    let macos = plan.installed.join("Contents").join("MacOS");
    let helpers = plan.installed.join("Contents").join("Helpers");
    let other = root().join("Other.app").join("Contents").join("MacOS");
    let daemon = macos.join("notchling");
    let embed = helpers.join("notchling-embed");
    let app = macos.join("Notchling");
    let elsewhere = other.join("notchling");
    format!(
        "  111 {}\n  222 {}\n  333 {}\n  444 {}\n",
        app.display(),
        daemon.display(),
        elsewhere.display(),
        embed.display()
    )
}

fn gone(plan: &SwapPlan) -> Arc<Gone> {
    Arc::new(Gone {
        listing: listing(plan),
        ..Gone::default()
    })
}

fn kills(runner: &Gone) -> Vec<Vec<String>> {
    let calls = runner.calls.lock().unwrap().clone();
    calls.into_iter().filter(|argv| argv[0] == KILL).collect()
}

#[test]
fn a_pid_that_started_again_since_the_plan_is_never_signalled() {
    let plan = sample(Some(111), Some(222));
    let runner = Arc::new(Gone {
        listing: listing(&plan),
        restarted: true,
        ..Gone::default()
    });
    let host = LiveHost::with_runner(runner.clone(), None, &plan);
    assert!(host.stop_app().is_err());
    assert!(host.stop_daemon().is_err());
    assert!(kills(&runner).is_empty());
    let unknown = sample(Some(111), None).started(None, None);
    let runner = gone(&unknown);
    let host = LiveHost::with_runner(runner.clone(), None, &unknown);
    assert!(host.stop_app().is_err());
    assert!(kills(&runner).is_empty());
}

#[test]
fn the_start_time_is_read_with_ps() {
    let argv = started_argv(4242);
    assert_eq!(argv, [PS, "-o", "lstart=", "-p", "4242"]);
    let runner = gone(&sample(None, None));
    assert_eq!(started_of(runner.as_ref(), 4242).as_deref(), Some(STARTED));
}

#[test]
fn the_stop_list_is_only_the_app_and_daemon_of_this_install() {
    assert_eq!(stop_list(&sample(Some(111), Some(222))), vec![111, 222]);
    assert_eq!(stop_list(&sample(None, Some(222))), vec![222]);
    assert_eq!(stop_list(&sample(Some(1), Some(0))), Vec::<u32>::new());
}

#[test]
fn only_processes_inside_the_installed_bundle_are_ours() {
    let plan = sample(None, None);
    assert_eq!(owned(&listing(&plan), &plan.installed), vec![111, 222, 444]);
    assert!(owned("garbage\n\n", &plan.installed).is_empty());
}

#[test]
fn stopping_signals_only_those_pids_and_never_by_name() {
    let plan = sample(Some(111), Some(222));
    let runner = gone(&plan);
    let host = LiveHost::with_runner(runner.clone(), None, &plan);
    host.stop_app().unwrap();
    host.stop_daemon().unwrap();
    let want = vec![
        kill_argv("-TERM", 111),
        kill_argv("-0", 111),
        kill_argv("-TERM", 222),
        kill_argv("-0", 222),
    ];
    assert_eq!(kills(&runner), want);
}

#[test]
fn a_pid_outside_the_bundle_is_never_signalled() {
    let plan = sample(Some(333), None);
    let runner = gone(&plan);
    let host = LiveHost::with_runner(runner.clone(), None, &plan);
    assert!(host.stop_app().is_err());
    assert!(kills(&runner).is_empty());
}

#[test]
fn a_failed_signal_is_an_error_only_while_the_process_lives() {
    let plan = sample(Some(111), None);
    let runner = Arc::new(Gone {
        listing: listing(&plan),
        term_fails: true,
        alive: true,
        ..Gone::default()
    });
    let host = LiveHost::with_runner(runner, None, &plan);
    assert!(host.stop_app().is_err());
    let runner = Arc::new(Gone {
        listing: listing(&plan),
        term_fails: true,
        ..Gone::default()
    });
    let host = LiveHost::with_runner(runner, None, &plan);
    assert!(host.stop_app().is_ok());
}

#[test]
fn a_rollback_stops_every_live_process_of_the_new_bundle() {
    let plan = sample(Some(9001), Some(9002));
    let runner = gone(&plan);
    let host = LiveHost::with_runner(runner.clone(), None, &plan);
    host.stop_new(&plan.installed).unwrap();
    let terms: Vec<String> = kills(&runner)
        .into_iter()
        .filter(|argv| argv[1] == "-TERM")
        .map(|argv| argv[2].clone())
        .collect();
    assert_eq!(terms, ["111", "222", "444"]);
    assert!(host.stop_new(&root().join("Other.app")).is_err());
}

#[test]
fn a_plan_without_pids_stops_nothing() {
    let plan = sample(None, None);
    let runner = gone(&plan);
    let host = LiveHost::with_runner(runner.clone(), None, &plan);
    host.stop_app().unwrap();
    host.stop_daemon().unwrap();
    assert!(runner.calls.lock().unwrap().is_empty());
}

#[test]
fn the_new_daemon_counts_only_when_it_reports_the_new_version() {
    assert!(reports(Some(&json!({"current": "2.10.0"})), "2.10.0"));
    assert!(!reports(Some(&json!({"current": "2.9.0"})), "2.10.0"));
    assert!(!reports(None, "2.10.0"));
}

#[test]
fn only_the_helper_copy_folder_is_deleted() {
    let dir = std::env::temp_dir().join(format!("{HELPER_NAME}-42"));
    let exe = dir.join(HELPER_NAME);
    assert_eq!(helper_dir(&exe), Some(dir.as_path()));
    let real = root().join("Notchling.app").join("notchling");
    assert_eq!(helper_dir(&real), None);
    let named = root().join(HELPER_NAME);
    assert_eq!(helper_dir(&named), None);
}

#[test]
fn a_folder_that_cannot_be_written_stops_nothing() {
    assert!(writable(&std::env::temp_dir()));
    assert!(!writable(&root().join("missing").join("deeper")));
}

#[test]
fn a_pid_that_already_exited_counts_as_stopped() {
    let plan = sample(Some(555), Some(666));
    let runner = gone(&plan);
    let host = LiveHost::with_runner(runner.clone(), None, &plan);
    host.stop_app().unwrap();
    host.stop_daemon().unwrap();
    assert!(kills(&runner).is_empty());
    assert!(running(&listing(&plan), 333));
    assert!(!running(&listing(&plan), 33));
    assert!(!running("garbage\n", 555));
}

#[test]
fn the_redeemed_team_must_be_confirmed_by_the_daemon() {
    let team = json!({"releaseTeam": "RELEASE123"});
    assert_eq!(redeemed_team(&team), Ok(Some("RELEASE123".to_string())));
    assert_eq!(redeemed_team(&json!({"releaseTeam": null})), Ok(None));
    assert!(redeemed_team(&json!({"current": "2.9.0"})).is_err());
    assert!(redeemed_team(&json!({"releaseTeam": "not a team"})).is_err());
    assert!(redeemed_team(&json!({"releaseTeam": 7})).is_err());
}
