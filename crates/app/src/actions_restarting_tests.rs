use super::*;
use std::collections::VecDeque;

struct Fake(Mutex<VecDeque<Option<ClientError>>>);

impl Transport for Fake {
    fn call(&self, _op: &str, _args: Value) -> Result<Value, ClientError> {
        match self.0.lock().unwrap().pop_front().flatten() {
            Some(error) => Err(error),
            None => Ok(json!({"acting": true})),
        }
    }
}

const FED: Option<Link> = Some(Link::Daemon);
const SLOW: Option<Link> = Some(Link::Slow);
const WORDS: &str = "Notchling is restarting its background service…";

fn answers(list: Vec<Option<ClientError>>) -> Actions {
    Actions::over(Box::new(Fake(Mutex::new(VecDeque::from(list)))))
}

fn closed() -> Option<ClientError> {
    Some(ClientError::Closed)
}

fn slow() -> Option<ClientError> {
    Some(ClientError::Timeout)
}

#[test]
fn calls_closed_while_the_list_still_comes_read_as_a_restart_until_one_is_answered() {
    let actions = answers(vec![None, closed(), closed(), closed(), None]);
    assert_eq!(actions.refresh(), Acting::On);
    assert!(!actions.asks_again());
    actions.refresh();
    for _ in 0..2 {
        actions.refresh();
        assert_eq!(actions.acting_over(FED), Acting::Restarting);
        assert_eq!(actions.acting_over(Some(Link::Down)), Acting::Detached);
        assert_eq!(actions.acting_over(None), Acting::Detached);
        assert!(actions.asks_again(), "sooner than usual");
        assert!(!actions.slow_over(FED));
    }
    let control = actions.acting_over(FED).control();
    assert_eq!((control.enabled, control.tooltip), (false, Some(WORDS)));
    actions.refresh();
    assert_eq!(actions.acting_over(FED), Acting::On);
    assert!(!actions.asks_again());
}

#[test]
fn a_box_that_two_closed_calls_turned_off_is_asked_about_until_it_is_on() {
    let actions = answers(vec![None, closed(), closed(), None, slow(), None]);
    assert_eq!(actions.refresh(), Acting::On);
    actions.refresh();
    actions.refresh();
    assert!(actions.read(&Request::question("s1")).is_ok());
    assert_eq!(actions.acting_over(FED), Acting::Detached);
    assert!(actions.asks_again(), "the daemon answers, so ask it");
    actions.refresh();
    assert!(actions.asks_again(), "a slow answer says nothing");
    assert_eq!(actions.refresh(), Acting::On);
    assert!(!actions.asks_again());
    assert!(!Actions::fixed(Acting::Detached).asks_again());
}

#[test]
fn one_closed_call_keeps_the_reply_box_on_whichever_call_it_was() {
    let calls: [fn(&Actions); 5] = [
        |actions| {
            actions.refresh();
        },
        |actions| assert!(actions.send(&Request::send("s1", "hi")).is_err()),
        |actions| assert!(actions.read(&Request::question("s1")).is_err()),
        |actions| assert!(actions.read_full(&Request::question("s1")).is_err()),
        |actions| assert!(actions.choose(true).is_err()),
    ];
    for (n, call) in calls.iter().enumerate() {
        let actions = answers(vec![None, closed(), None, closed(), closed()]);
        assert_eq!(actions.refresh(), Acting::On);
        call(&actions);
        assert_eq!(actions.acting_over(FED), Acting::On, "call {n}");
        assert!(!actions.slow_over(FED), "call {n}");
        assert!(actions.asks_again(), "call {n}: and it is asked again soon");
        assert_eq!(actions.refresh(), Acting::On);
        assert!(!actions.asks_again());
        call(&actions);
        call(&actions);
        assert_eq!(actions.acting_over(FED), Acting::Restarting, "call {n}");
    }
}

#[test]
fn a_mac_that_answers_slowly_keeps_the_reply_box_on_and_reads_as_slow() {
    let mut list = vec![None];
    list.extend((0..8).map(|_| slow()));
    list.push(None);
    let actions = answers(list);
    let said: Vec<(Acting, bool)> = (0..10)
        .map(|_| {
            actions.refresh();
            (actions.acting_over(FED), actions.slow_over(FED))
        })
        .collect();
    let slowly: Vec<bool> = said.iter().map(|(_, slow)| *slow).collect();
    assert!(said.iter().all(|(acting, _)| *acting == Acting::On));
    assert_eq!(slowly[..3], [false; 3], "one or two are nothing to tell");
    assert_eq!(slowly[3..9], [true; 6]);
    assert!(!slowly[9], "an answer ends it");
}

#[test]
fn a_link_that_waits_for_the_next_daemon_reads_as_a_restart_whatever_was_said() {
    let actions = answers(vec![None]);
    assert_eq!(actions.refresh(), Acting::On);
    let waits = Some(Link::Restarting);
    assert_eq!(actions.acting_over(waits), Acting::Restarting);
    assert!(!actions.slow_over(waits));
    let later = Some(Link::Reconnecting);
    assert_eq!(actions.acting_over(later), Acting::Detached);
    assert_eq!(Actions::fixed(Acting::On).acting_over(waits), Acting::On);
}

#[test]
fn a_slow_link_keeps_what_was_said_and_reads_as_slow() {
    let actions = answers(vec![None]);
    assert_eq!(actions.refresh(), Acting::On);
    assert_eq!(actions.acting_over(SLOW), Acting::On);
    assert!(actions.slow_over(SLOW));
    assert!(!actions.slow_over(FED));
    let fixed = Actions::fixed(Acting::On);
    assert!(!fixed.slow_over(SLOW), "a fixture asks no daemon");
}
