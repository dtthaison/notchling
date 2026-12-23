use super::*;
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::Duration;

#[test]
fn waiting_for_the_verdict_sleeps_until_it_is_given() {
    for whole in [true, false] {
        let verdict = Arc::new(Verdict::default());
        let (heard, hears) = channel();
        let waiting = verdict.clone();
        std::thread::spawn(move || heard.send(waiting.whole()));
        assert!(hears.recv_timeout(Duration::from_millis(300)).is_err());
        verdict.set(whole);
        assert_eq!(hears.recv_timeout(Duration::from_secs(20)), Ok(whole));
        assert!(verdict.wakes() <= 3, "woke {} times", verdict.wakes());
    }
}
