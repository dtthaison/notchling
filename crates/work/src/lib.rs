pub mod bots;
pub mod checks;
pub mod delegate_ledger;
pub mod delivery;
pub mod github;
pub mod release;

#[cfg(test)]
pub(crate) fn install_test_words() {
    use notchling_engine::words::{Arg, Resolver};
    notchling_engine::words::install(Resolver {
        text: |key| notchling_locale::lookup(key).map(|t| t.get()),
        say: |key, args| {
            let args: Vec<notchling_locale::Arg<'_>> = args
                .iter()
                .map(|arg| match arg {
                    Arg::Str(s) => notchling_locale::Arg::Str(s),
                    Arg::Num(n) => notchling_locale::Arg::Num(n.0.into()),
                })
                .collect();
            notchling_locale::format_key(key, &args)
        },
    });
}
#[cfg(test)]
mod store_host;
#[cfg(test)]
mod test_golden;
#[cfg(test)]
mod test_tmp;

pub fn crate_name() -> &'static str {
    "work"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_itself() {
        assert_eq!(crate_name(), "work");
    }
}
