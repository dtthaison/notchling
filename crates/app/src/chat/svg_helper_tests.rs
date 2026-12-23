use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::time::Duration;

use super::{order, picture, Refusal, Turns};
use crate::chat::image_fit::{Fit, Room};

#[derive(Default)]
struct Woken(AtomicUsize);

impl Wake for Woken {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

fn once<F: Future>(future: std::pin::Pin<&mut F>, woken: &Arc<Woken>) -> Poll<F::Output> {
    let waker = Waker::from(woken.clone());
    future.poll(&mut Context::from_waker(&waker))
}

#[test]
fn two_draw_at_once_and_a_freed_turn_wakes_the_one_that_waits() {
    let turns = Turns::default();
    let woken = Arc::new(Woken::default());
    let Poll::Ready(first) = once(pin!(turns.take()), &woken) else {
        panic!("the first waits");
    };
    let Poll::Ready(_second) = once(pin!(turns.take()), &woken) else {
        panic!("the second waits");
    };
    let mut third = pin!(turns.take());
    assert!(once(third.as_mut(), &woken).is_pending());
    assert_eq!(woken.0.load(Ordering::SeqCst), 0);
    drop(first);
    assert_eq!(woken.0.load(Ordering::SeqCst), 1);
    assert!(once(third.as_mut(), &woken).is_ready());
}

fn sent(width: u32, height: u32, pixels: usize) -> Vec<u8> {
    let mut bytes = [width.to_le_bytes(), height.to_le_bytes()].concat();
    bytes.resize(bytes.len() + pixels, 7);
    bytes
}

#[test]
fn only_a_whole_picture_of_a_size_that_fits_is_taken() {
    let taken = |bytes: Vec<u8>| picture(bytes.as_slice()).map(|p| p.dimensions());
    assert_eq!(taken(sent(2, 3, 24)), Some((2, 3)));
    assert_eq!(taken(sent(2, 3, 25)), Some((2, 3)));
    assert_eq!(taken(sent(2, 3, 23)), None);
    assert_eq!(taken(sent(0, 3, 0)), None);
    assert_eq!(taken(sent(40_001, 1, 0)), None);
    assert_eq!(taken(sent(u32::MAX, u32::MAX, 8)), None);
    assert_eq!(taken(vec![1, 0]), None);
}

#[test]
fn an_order_is_read_back_from_the_flags() {
    let room = Room {
        width: 20,
        height: 10,
        fit: Fit::Contain,
    };
    assert_eq!(
        order("20", "10", "contain", "1500"),
        Some((room, Duration::from_millis(1500)))
    );
    assert_eq!(order("20", "0", "cover", "1500"), None);
    assert_eq!(order("20", "10", "stretch", "1500"), None);
    assert_eq!(order("-1", "10", "cover", "1500"), None);
    assert_eq!(order("20", "10", "cover", "0"), None);
    assert_eq!(order("20", "10", "cover", "60001"), None);
}

#[test]
fn only_what_may_go_better_next_time_is_tried_again() {
    for again in [Refusal::Start, Refusal::Late, Refusal::Ended(None)] {
        assert!(again.temporary(), "{again}");
    }
    let lasting = [
        Refusal::Unread,
        Refusal::TooBig,
        Refusal::Answer,
        Refusal::Ended(Some(super::FAILED)),
        Refusal::Ended(Some(super::CRASHED)),
        Refusal::Ended(Some(crate::memory_cap::OVER)),
    ];
    for refusal in lasting {
        assert!(!refusal.temporary(), "{refusal}");
    }
}
