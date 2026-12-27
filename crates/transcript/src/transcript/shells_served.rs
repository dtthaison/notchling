use super::{read_word, AFTER_LOOP};

pub const QUIET_AFTER_S: u64 = 2 * 60 * 60;

const WRAPPERS: [&str; 8] = [
    "bunx",
    "caffeinate",
    "env",
    "exec",
    "nice",
    "nohup",
    "npx",
    "time",
];

const RUNNERS: [(&str, &str); 4] = [
    ("bundle", "exec"),
    ("pnpm", "exec"),
    ("poetry", "run"),
    ("uv", "run"),
];

const SERVERS: [&str; 14] = [
    "fswatch",
    "gunicorn",
    "http-server",
    "http.server",
    "live-server",
    "mongod",
    "ngrok",
    "nodemon",
    "parcel",
    "redis-server",
    "serve",
    "uvicorn",
    "watchexec",
    "webpack-dev-server",
];

const SERVING: [(&str, &[&str]); 16] = [
    ("astro", &["dev", "preview"]),
    ("caddy", &["file-server", "run"]),
    ("cargo", &["watch"]),
    ("flask", &["run"]),
    ("flutter", &["run"]),
    ("hugo", &["serve", "server"]),
    ("jekyll", &["s", "serve"]),
    ("mkdocs", &["serve"]),
    ("next", &["dev", "start"]),
    ("ng", &["serve"]),
    ("nuxt", &["dev", "preview"]),
    ("ollama", &["serve"]),
    ("rails", &["s", "server"]),
    ("storybook", &["dev"]),
    ("webpack", &["serve"]),
    ("wrangler", &["dev"]),
];

const SCRIPT_RUNNERS: [&str; 4] = ["bun", "npm", "pnpm", "yarn"];

const SERVING_SCRIPTS: [&str; 5] = ["dev", "preview", "serve", "start", "watch"];

const VALUED_BEFORE_A_SCRIPT: [&str; 7] = [
    "--cwd",
    "--dir",
    "--filter",
    "--prefix",
    "--workspace",
    "-C",
    "-w",
];

const WATCHES_WHEN_TOLD: [&str; 16] = [
    "bun",
    "deno",
    "esbuild",
    "jest",
    "mocha",
    "node",
    "npm",
    "pnpm",
    "rollup",
    "sass",
    "tailwindcss",
    "tsc",
    "tsup",
    "tsx",
    "webpack",
    "yarn",
];

const WATCHES_ON_W: [&str; 4] = ["rollup", "sass", "tailwindcss", "tsc"];

struct Piece {
    words: Vec<String>,
    piped: bool,
}

fn pieces(command: &str) -> Option<Vec<Piece>> {
    let joined = command.replace("\\\n", " ");
    let mut rest = joined.as_str();
    let mut found = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut piped = false;
    loop {
        rest = rest.trim_start_matches([' ', '\t']);
        let Some(c) = rest.chars().next() else {
            break;
        };
        if c == '#' {
            rest = rest.find('\n').map_or("", |at| &rest[at..]);
            continue;
        }
        if c == '<' || c == '>' || rest.starts_with("&>") {
            if words
                .last()
                .is_some_and(|w| w.chars().all(|d| d.is_ascii_digit()))
            {
                words.pop();
            }
            rest = rest.trim_start_matches(['<', '>', '&', '|']);
            if let Some((_, tail)) = read_word(rest) {
                rest = tail;
            }
            continue;
        }
        if matches!(c, ';' | '\n' | '&' | '|' | '(' | ')') {
            let either = rest.starts_with("||") || rest.starts_with("&&");
            let pipe = c == '|' && !either;
            let ended = !words.is_empty();
            if ended {
                found.push(Piece {
                    words: std::mem::take(&mut words),
                    piped,
                });
            }
            piped = pipe || (piped && !ended);
            let both = either || rest.starts_with("|&");
            rest = &rest[if both { 2 } else { 1 }..];
            continue;
        }
        let (word, tail) = read_word(rest)?;
        if tail.len() >= rest.len() {
            return None;
        }
        words.push(word.text);
        rest = tail;
    }
    if !words.is_empty() {
        found.push(Piece { words, piped });
    }
    Some(found)
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn after_flags(mut words: &[String]) -> &[String] {
    while let Some((first, after)) = words.split_first() {
        if !first.starts_with('-') {
            break;
        }
        words = if first == "-n" || first == "-u" {
            after.get(1..).unwrap_or_default()
        } else {
            after
        };
    }
    words
}

fn program_of(words: &[String]) -> Option<(&str, &[String])> {
    let mut rest = words;
    loop {
        let (first, after) = rest.split_first()?;
        if is_assignment(first) {
            rest = after;
            continue;
        }
        let name = first.rsplit('/').next()?;
        if WRAPPERS.contains(&name) {
            rest = after_flags(after);
            continue;
        }
        let runs = after
            .first()
            .is_some_and(|sub| RUNNERS.iter().any(|(p, s)| *p == name && s == sub));
        if runs {
            rest = after_flags(&after[1..]);
            continue;
        }
        return Some((name, after));
    }
}

fn short_flag(word: &str, flag: char) -> bool {
    word.strip_prefix('-')
        .is_some_and(|flags| !flags.starts_with('-') && flags.contains(flag))
}

fn follows(args: &[String]) -> bool {
    args.iter().any(|a| {
        a == "--follow" || a.starts_with("--follow=") || short_flag(a, 'f') || short_flag(a, 'F')
    })
}

fn follows_after(args: &[String], subcommand: &str) -> bool {
    args.iter()
        .position(|a| a == subcommand)
        .is_some_and(|at| follows(&args[at + 1..]))
}

fn plain_words(args: &[String]) -> impl Iterator<Item = &str> {
    let mut skip = false;
    args.iter().map(String::as_str).filter(move |word| {
        if std::mem::take(&mut skip) {
            return false;
        }
        skip = VALUED_BEFORE_A_SCRIPT.contains(word);
        !word.starts_with('-')
    })
}

fn script_serves(args: &[String]) -> bool {
    let mut words = plain_words(args);
    let script = match words.next() {
        Some("run" | "run-script") => words.next(),
        other => other,
    };
    script.is_some_and(|script| {
        let mut parts = script.split(':');
        parts
            .next()
            .is_some_and(|head| SERVING_SCRIPTS.contains(&head))
            || parts.any(|part| part == "watch")
    })
}

fn told_to_watch(program: &str, args: &[String]) -> bool {
    let long = WATCHES_WHEN_TOLD.contains(&program)
        && args
            .iter()
            .any(|a| a == "--watch" || a.starts_with("--watch="));
    long || (WATCHES_ON_W.contains(&program) && args.iter().any(|a| a == "-w"))
}

fn serves(program: &str, args: &[String]) -> bool {
    if SERVERS.contains(&program) || told_to_watch(program, args) {
        return true;
    }
    let has = |word: &str| args.iter().any(|a| a == word);
    let first = args.first().map(String::as_str);
    match program {
        "vite" => {
            first.is_none_or(|a| a.starts_with('-') || ["dev", "preview", "serve"].contains(&a))
        }
        "tail" => follows(args) && !args.iter().any(|a| a.starts_with("--pid")),
        "journalctl" => follows(args),
        "log" => first == Some("stream"),
        "ssh" => args.iter().any(|a| short_flag(a, 'N')),
        "cloudflared" => has("tunnel"),
        "kubectl" => has("port-forward") || follows_after(args, "logs"),
        "docker" | "docker-compose" | "podman" => {
            let composed = program == "docker-compose" || has("compose");
            let attached = !args.iter().any(|a| a == "--detach" || short_flag(a, 'd'));
            follows_after(args, "logs") || (composed && has("up") && attached)
        }
        p if p.starts_with("python") => {
            has("runserver")
                || args
                    .iter()
                    .position(|a| a == "-m")
                    .and_then(|at| args[at + 1..].split_first())
                    .is_some_and(|(module, rest)| serves(module, rest))
        }
        p if SCRIPT_RUNNERS.contains(&p) => script_serves(args),
        _ => plain_words(args).next().is_some_and(|sub| {
            SERVING
                .iter()
                .any(|(p, subs)| *p == program && subs.contains(&sub))
        }),
    }
}

fn passes_on(words: &[String]) -> bool {
    let Some((program, args)) = program_of(words) else {
        return false;
    };
    match program {
        "cat" | "tee" => true,
        "egrep" | "grep" => !args.iter().any(|a| {
            ["--quiet", "--silent"].contains(&a.as_str())
                || a.starts_with("--max-count")
                || a.starts_with("--files-with")
                || ['L', 'l', 'm', 'q'].iter().any(|f| short_flag(a, *f))
        }),
        _ => false,
    }
}

pub fn quiet_by_nature(command: &str) -> bool {
    let Some(mut left) = pieces(command) else {
        return false;
    };
    while let Some(start) = left.iter().rposition(|piece| !piece.piped) {
        let line = left.split_off(start);
        let Some((head, after)) = line.split_first() else {
            return false;
        };
        let Some((program, args)) = program_of(&head.words) else {
            return false;
        };
        if !AFTER_LOOP.contains(&program) {
            return serves(program, args) && after.iter().all(|p| passes_on(&p.words));
        }
    }
    false
}
