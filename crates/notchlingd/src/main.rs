use notchling_notchlingd::cli;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == [notchling_engine::bots::channels::telegram::CHILD] {
        notchling_notchlingd::bots_broker::channel::serve();
        return;
    }
    if let [first, kind, mime] = args.as_slice() {
        if first == notchling_engine::bots::personal::media::thumbs::CHILD_ARG {
            use std::io::Write;
            let out = notchling_engine::bots::personal::media::thumbs::serve(
                kind,
                mime,
                &mut std::io::stdin().lock(),
            );
            let _ = std::io::stdout().lock().write_all(&out);
            std::process::exit(0);
        }
    }
    let command = match cli::parse(args.clone()) {
        Ok(command) => command,
        Err(_) if args.first().is_some_and(|a| a == "hook" || a == "agy-hook") => {
            std::process::exit(0)
        }
        Err(message) => {
            let json = notchling_notchlingd::contract::wants_json(&args);
            let failure = notchling_notchlingd::contract::Failure::usage(format!(
                "notchling: {message}\n\n{}",
                cli::usage()
            ));
            std::process::exit(failure.report(json));
        }
    };
    std::process::exit(notchling_notchlingd::run(command));
}
