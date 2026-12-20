macro_rules! families {
    ($($family:ident),* $(,)?) => {
        $(
            mod $family;
            pub use $family::*;
        )*
        pub const FAMILIES: &[&str] = &[$(stringify!($family)),*];
        pub const SOURCES: &[&str] = &[$(include_str!(concat!(stringify!($family), ".rs"))),*];
    };
}

families! {
    accounts,
    agent,
    agy,
    app_update,
    ask,
    bots,
    bots_channel,
    bots_media,
    bots_memory,
    bots_page,
    bots_personal,
    bots_review,
    bots_secret,
    bots_skill,
    bots_soul,
    bots_verify,
    bridge,
    checks,
    claude,
    cluster,
    codex,
    consent,
    cost,
    delegate,
    delivery,
    embed,
    git,
    github,
    inbox,
    install,
    jobs,
    lanes,
    log,
    machines,
    organizations,
    other,
    outbox,
    outputs,
    projects,
    providers,
    release,
    session,
    sessions,
    settings,
    shells,
    vault,
    versions,
    work,
}
