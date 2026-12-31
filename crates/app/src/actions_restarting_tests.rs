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
const WORDS: &str = "Notchling is restarting its background service…";

fn answers(list: Vec<Option<ClientError>>) -> Actions {
    Actions::over(Box::new(Fake(Mutex::new(VecDeque::from(list)))))
}

#[test]
fn calls_closed_while_the_list_still_comes_read_as_a_restart_until_one_is_answered() {
    let closed = || Some(ClientError::Closed);
    let actions = answers(vec![None, closed(), closed(), None]);
    assert_eq!(actions.refresh(), Acting::On);
    assert!(!actions.asks_again());
    for _ in 0..2 {
        actions.refresh();
        assert_eq!(actions.acting_over(FED), Acting::Restarting);
        assert_eq!(actions.acting_over(Some(Link::Down)), Acting::Detached);
        assert_eq!(actions.acting_over(None), Acting::Detached);
        assert!(actions.asks_again(), "sooner than usual");
    }
    let control = actions.acting_over(FED).control();
    assert_eq!((control.enabled, control.tooltip), (false, Some(WORDS)));
    actions.refresh();
    assert_eq!(actions.acting_over(FED), Acting::On);
    assert!(!actions.asks_again());
}

#[test]
fn one_or_two_slow_answers_are_a_busy_mac_and_a_third_is_a_daemon_that_does_not_answer() {
    let slow = || Some(ClientError::Timeout);
    let actions = answers(vec![None, slow(), slow(), slow(), None]);
    let said: Vec<Acting> = (0..5)
        .map(|_| {
            actions.refresh();
            actions.acting_over(FED)
        })
        .collect();
    let (on, restarting) = (Acting::On, Acting::Restarting);
    assert_eq!(said, [on, on, on, restarting, on]);
}

#[test]
fn a_link_that_waits_for_the_next_daemon_reads_as_a_restart_whatever_was_said() {
    let actions = answers(vec![None]);
    assert_eq!(actions.refresh(), Acting::On);
    let waits = Some(Link::Restarting);
    assert_eq!(actions.acting_over(waits), Acting::Restarting);
    let later = Some(Link::Reconnecting);
    assert_eq!(actions.acting_over(later), Acting::Detached);
    assert_eq!(Actions::fixed(Acting::On).acting_over(waits), Acting::On);
}
