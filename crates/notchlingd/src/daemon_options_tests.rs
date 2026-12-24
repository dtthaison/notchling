#[test]
fn the_daemon_ends_the_running_vault_commands_when_it_stops() {
    let running = super::daemon_options().running.expect("a list to end");
    assert!(std::ptr::eq(
        running,
        &notchling_engine::vault::exec::RUNNING
    ));
}
