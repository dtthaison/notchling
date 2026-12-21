use notchling_engine::words::{Arg, Resolver};

pub fn install() {
    notchling_engine::words::install(resolver());
}

pub fn resolver() -> Resolver {
    Resolver {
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
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn install_makes_engine_words_the_locale_words() {
        super::install();
        assert!(notchling_engine::words::installed());
        assert_eq!(
            notchling_engine::words::delegate::needs_checks(),
            notchling_locale::delegate::needs_checks()
        );
        assert_eq!(
            notchling_engine::words::chat::folder_gone("/x"),
            notchling_locale::chat::folder_gone("/x")
        );
    }
}
