#[test]
fn the_daemon_ends_the_running_vault_commands_when_it_stops() {
    let running = super::daemon_options().running.expect("a list to end");
    assert!(std::ptr::eq(
        running,
        &notchling_engine::vault::exec::RUNNING
    ));
}

#[cfg(unix)]
#[test]
fn only_the_real_daemon_sees_every_program_of_the_mac() {
    let sees_all = |options: super::daemon::DaemonOptions| options.pids.list().contains(&1);
    assert!(sees_all(super::daemon_options()));
    assert!(!sees_all(super::daemon::DaemonOptions::default()));
}
