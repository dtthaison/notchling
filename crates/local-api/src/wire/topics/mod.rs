macro_rules! areas {
    ($($area:ident),* $(,)?) => {
        $(
            mod $area;
            pub use $area::*;
        )*
        #[cfg(test)]
        pub(crate) const AREAS: &[&str] = &[$(stringify!($area)),*];
        #[cfg(test)]
        pub(crate) const SOURCES: &[&str] = &[$(include_str!(concat!(stringify!($area), ".rs"))),*];
    };
}

areas! {
    accounts,
    ask,
    bridge,
    chat,
    cluster,
    embed,
    inbox,
    log,
    mine,
    outbox,
    reload,
    sessions,
    settings,
    vault,
    versions,
    work,
}
