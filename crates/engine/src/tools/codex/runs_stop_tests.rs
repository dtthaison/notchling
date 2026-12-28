use super::*;

fn interrupted(exit: ExitInfo) -> FakeRun {
    let mut run = FakeRun::held(&[STARTED, TURN_STARTED]).stderr("error: interrupted");
    run.on_interrupt = exit;
    run
}

fn failed_exit() -> ExitInfo {
    ExitInfo {
        code: Some(1),
        signaled: false,
    }
}

#[test]
fn stopping_every_turn_leaves_no_reason_however_it_exits() {
    for exit in exits_after_a_stop() {
        for switched_off in [true, false] {
            let (runs, spawner, sink) = setup();
            let on = switch(&runs);
            spawner.push(interrupted(exit));
            assert_eq!(
                runs.send_if_idle(request("more", Some("sess-1"))),
                went_out()
            );
            on.store(!switched_off, Ordering::SeqCst);
            runs.stop_all();
            let why = format!("{exit:?} {switched_off}");
            assert_eq!(sink.wait_for(2)[1], ended("sess-1", None), "{why}");
            idle(&runs);
        }
    }
}

#[test]
fn a_turn_the_switch_cuts_as_it_starts_has_no_reason() {
    for session in [Some("sess-1"), None] {
        let (runs, spawner, sink) = setup();
        let off = switch(&runs);
        spawner.on_spawn(Box::new(move || off.store(false, Ordering::SeqCst)));
        spawner.push(interrupted(failed_exit()));
        let _ = runs.send_if_idle(request("more", session));
        assert_eq!(sink.wait_for(2)[1], ended("sess-1", None), "{session:?}");
        idle(&runs);
    }
}

#[test]
fn a_waiting_message_the_switch_cuts_has_no_reason() {
    let (runs, spawner, sink) = setup();
    let off = switch(&runs);
    spawner.push(FakeRun::held(&[DONE]));
    spawner.push(interrupted(failed_exit()));
    runs.send(request("first", Some("sess-1"))).expect("sends");
    runs.send(request("second", Some("sess-1")))
        .expect("queues");
    spawner.on_spawn(Box::new(move || off.store(false, Ordering::SeqCst)));
    spawner.processes()[0].release();
    assert_eq!(sink.wait_for(5)[4], ended("sess-1", None));
    idle(&runs);
}

#[test]
fn a_quit_while_a_turn_starts_leaves_no_reason_however_it_exits() {
    for exit in exits_after_a_stop() {
        let (runs, spawner, sink) = setup();
        let mut run = FakeRun::held(&[STARTED]);
        run.on_interrupt = exit;
        spawner.push(run);
        let sent = resumed_late(&runs, &spawner, |runs, _| runs.stop_waiting());
        assert_eq!(sent, Err(SendError::Cut), "{exit:?}");
        assert_eq!(sink.wait_for(2)[1], ended("sess-1", None), "{exit:?}");
        idle(&runs);
    }
}
