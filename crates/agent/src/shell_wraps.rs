use crate::auto_shell::{name_of, SCRIPTS, SHELLS};
use crate::shell_paths::{unclear, SYSTEM_BINS};
use crate::shell_programs::{program, Program};
use crate::shell_split::{assignment, read_by_its_head, Command};

const ALARMS: &[&str] = &["alarm shift; exec @ARGV", "alarm shift @ARGV; exec @ARGV"];
const WRAPS_MOST: usize = 32;
pub(crate) const KEYWORDS: &[&str] = &[
    "if", "then", "elif", "else", "while", "until", "do", "!", "{", "}", "fi", "done", "esac",
];
const XARGS: &[&str] = &[
    "-n",
    "-I",
    "-P",
    "-L",
    "-s",
    "-E",
    "-d",
    "-a",
    "-R",
    "-J",
    "-S",
    "--max-args",
    "--max-procs",
    "--max-lines",
    "--max-chars",
    "--delimiter",
    "--arg-file",
    "--process-slot-var",
];

const RUNS: &[(&str, &[&str])] = &[
    ("asdf rbenv pyenv nodenv bundle yarn", &["exec"]),
    ("npm pnpm mise", &["exec", "x"]),
    ("poetry pipenv pdm rye hatch uv", &["run"]),
];
const RUN_VALUES: &[&str] = &[
    "-p",
    "-w",
    "-P",
    "--package",
    "--workspace",
    "--with",
    "--with-editable",
    "--with-requirements",
    "--python",
    "--extra",
    "--group",
    "--only-group",
    "--no-group",
    "--project",
    "--directory",
    "--env-file",
    "--index",
    "--index-url",
    "--extra-index-url",
    "--default-index",
    "--cache-dir",
];

#[derive(Clone, Debug, Default)]
pub(crate) struct Bare {
    pub cmd: Command,
    pub before: Vec<String>,
    pub moved: Option<String>,
    pub unread: bool,
}

pub(crate) fn without(cmd: &Command, first: usize) -> Command {
    let flags = |list: &[bool]| list.iter().skip(first).copied().collect();
    Command {
        env: cmd.env.clone(),
        words: cmd.words.iter().skip(first).cloned().collect(),
        glob: flags(&cmd.glob),
        open: flags(&cmd.open),
    }
}

fn options(words: &[String], valued: &[&str]) -> usize {
    let mut i = 0;
    while let Some(word) = words.get(i) {
        if !word.starts_with('-') || word == "-" {
            break;
        }
        let takes = valued.contains(&word.as_str());
        i += if takes { 2 } else { 1 };
        if word == "--" {
            break;
        }
    }
    i.min(words.len())
}

fn moved(own: &[String], names: &[&str]) -> Option<String> {
    let mut to = own.iter().enumerate().filter_map(|(at, arg)| {
        let name = names.iter().find(|name| arg.starts_with(**name))?;
        let rest = &arg[name.len()..];
        Some(match rest.strip_prefix('=').unwrap_or(rest) {
            "" => own.get(at + 1).cloned().unwrap_or_default(),
            attached => attached.to_string(),
        })
    });
    let first = to.next()?;
    Some(if to.next().is_some() {
        String::new()
    } else {
        first
    })
}

fn env_words(args: &[String], found: &mut Bare) -> Option<usize> {
    let valued = ["-u", "-C", "-P", "--unset", "--chdir"];
    let mut from = 0;
    loop {
        let more = options(&args[from..], &valued);
        let own = &args[from..from + more];
        found.unread |= own
            .iter()
            .any(|arg| arg.starts_with("-S") || arg.starts_with("--split-string"));
        found.moved = found.moved.take().or(moved(own, &["-C", "--chdir"]));
        from += more;
        if args.get(from).is_none_or(|arg| arg != "-") {
            break;
        }
        from += 1;
    }
    let set = args[from..].iter().take_while(|arg| assignment(arg));
    let set: Vec<String> = set.cloned().collect();
    let skip = from + set.len();
    if skip >= args.len() {
        return None;
    }
    found.cmd.env.extend(set);
    Some(skip)
}

fn tool_runs(name: &str, args: &[String], found: &mut Bare) -> Option<usize> {
    let first = args.first().map_or("", String::as_str);
    let has = |(names, subs): &&(&str, &[&str])| {
        names.split(' ').any(|own| own == name) && subs.contains(&first)
    };
    let from = match name {
        "npx" | "pnpx" | "bunx" => 0,
        "direnv" if first == "exec" => return Some(2),
        _ => RUNS.iter().find(has).map(|_| 1)?,
    };
    let more = options(&args[from..], RUN_VALUES);
    let own = &args[from..from + more];
    let script = |arg: &String| arg == "-c" || arg.starts_with("--call");
    found.unread |= name.starts_with("np") && own.iter().any(script);
    found.moved = found.moved.take().or(moved(own, &["--directory"]));
    Some(from + more)
}

fn as_python(name: &str, before: &[String], cmd: &mut Command) {
    let Some(first) = cmd.words.first().filter(|_| name == "uv") else {
        return;
    };
    let module = before.iter().any(|arg| arg == "-m" || arg == "--module");
    let script = before.iter().any(|arg| arg == "-s" || arg == "--script");
    let own: &[&str] = match () {
        _ if module => &["python3", "-m"],
        _ if script || first == "-" || first.ends_with(".py") => &["python3"],
        _ => return,
    };
    for word in own.iter().rev() {
        cmd.words.insert(0, word.to_string());
        cmd.glob.insert(0, false);
        cmd.open.insert(0, false);
    }
}

fn skipped(name: &str, args: &[String], found: &mut Bare) -> Option<usize> {
    let first = args.first().map(String::as_str);
    let skip = match name {
        "perl" => {
            let waits = args
                .get(1)
                .is_some_and(|code| ALARMS.contains(&code.trim()));
            return (first == Some("-e") && waits).then_some(3);
        }
        word if KEYWORDS.contains(&word) => 0,
        "nohup" | "builtin" | "noglob" | "nocorrect" => 0,
        "repeat" | "function" => 1,
        "command" if matches!(first, Some("-v" | "-V")) => args.len(),
        "command" => options(args, &[]),
        "exec" => options(args, &["-a"]),
        "time" => options(args, &["-f", "-o", "--format", "--output"]),
        "nice" => options(args, &["-n", "--adjustment"]),
        "xargs" => options(args, XARGS),
        "timeout" | "gtimeout" => options(args, &["-k", "-s", "--kill-after", "--signal"]) + 1,
        "caffeinate" => options(args, &["-t", "-w"]),
        "stdbuf" => options(args, &["-i", "-o", "-e", "--input", "--output", "--error"]),
        "arch" if !args.is_empty() => options(args, &["-arch", "-d", "-e"]),
        "xcrun" => options(args, &["-sdk", "--sdk", "-toolchain", "--toolchain"]),
        "coproc" => usize::from(args.get(1).is_some_and(|word| word == "{")),
        "env" => return env_words(args, found),
        _ => return tool_runs(name, args, found),
    };
    Some(skip)
}

pub(crate) fn strip(cmd: &Command) -> Bare {
    let mut found = Bare {
        cmd: cmd.clone(),
        ..Bare::default()
    };
    let mut wraps = 0;
    while let Some((head, args)) = found.cmd.words.clone().split_first() {
        wraps += 1;
        if wraps > WRAPS_MOST {
            found.unread = true;
            break;
        }
        let name = name_of(head);
        let Some(skip) = skipped(&name, args, &mut found) else {
            break;
        };
        let cut = (1 + skip).min(found.cmd.words.len());
        let own = found.cmd.words[..cut].to_vec();
        found.cmd = without(&found.cmd, cut);
        as_python(&name, &own, &mut found.cmd);
        found.before.extend(own);
        let leading = found.cmd.words.iter().take_while(|word| assignment(word));
        let leading = leading.count();
        let set = found.cmd.words[..leading].to_vec();
        found.cmd = without(&found.cmd, leading);
        found.cmd.env.extend(set);
    }
    found
}

pub(crate) fn bare(cmd: &Command) -> Command {
    strip(cmd).cmd
}

const WAITS: &[&str] = &["timeout", "gtimeout"];
const WAIT_SWITCHES: &[&str] = &["--preserve-status", "--foreground", "--verbose", "-v", "-p"];
const WAIT_VALUED: &[&str] = &["-k", "-s", "--kill-after", "--signal"];
const WAIT_ATTACHED: &[&str] = &["-k", "-s", "--kill-after=", "--signal="];

fn system_name(head: &str) -> Option<&str> {
    let Some(at) = head.rfind('/') else {
        return Some(head);
    };
    let (path, name) = head.split_at(at + 1);
    let system = !path.contains("..") && SYSTEM_BINS.iter().any(|bin| path.starts_with(bin));
    system.then_some(name)
}

fn plain(word: &str) -> bool {
    word.chars()
        .all(|c| c.is_ascii_alphanumeric() || "=._-".contains(c))
}

fn duration(word: &str) -> bool {
    let number = word.strip_suffix(['s', 'm', 'h', 'd']).unwrap_or(word);
    number.starts_with(|c: char| c.is_ascii_digit())
        && number.chars().all(|c| c.is_ascii_digit() || c == '.')
}

fn past_options(args: &[String]) -> Option<usize> {
    let mut at = 0;
    while let Some(word) = args.get(at).filter(|word| word.starts_with('-')) {
        let word = word.as_str();
        let attached = WAIT_ATTACHED
            .iter()
            .any(|start| word.len() > start.len() && word.starts_with(start));
        at += match () {
            _ if attached || WAIT_SWITCHES.contains(&word) => 1,
            _ if WAIT_VALUED.contains(&word) => 2,
            _ => return None,
        };
    }
    args.get(at).filter(|word| duration(word))?;
    Some(at + 1)
}

pub(crate) fn past_waits(words: &[String]) -> usize {
    let mut at = 0;
    while let Some((head, args)) = words.get(at..).and_then(<[String]>::split_first) {
        let name = head.rsplit('/').next().unwrap_or(head);
        let waits = WAITS.iter().any(|wait| wait.eq_ignore_ascii_case(name));
        let Some(used) = waits.then(|| past_options(args)).flatten() else {
            break;
        };
        at += used + 1;
    }
    at
}

fn hands_on_text(cmd: &Command) -> bool {
    let found = strip(cmd);
    if found.unread {
        return true;
    }
    let inner = &found.cmd;
    let Some((head, args)) = inner.words.split_first() else {
        return false;
    };
    if found.before.is_empty() {
        return false;
    }
    let name = name_of(head);
    let reads_code = SHELLS.contains(&name.as_str()) || SCRIPTS.contains(&name.as_str());
    head.contains(char::is_whitespace)
        || unclear(inner, head)
        || reads_code
            && match program(&name, args) {
                Program::Text | Program::Input => true,
                Program::File(at) => args.iter().take(at + 1).any(|arg| unclear(inner, arg)),
                Program::Module(_) | Program::Nothing => false,
            }
}

fn waited(cmd: &Command) -> Option<usize> {
    let (head, args) = cmd.words.split_first()?;
    let waits = system_name(head).is_some_and(|name| WAITS.contains(&name));
    if !waits || cmd.env.iter().any(|set| set.starts_with("PATH")) {
        return None;
    }
    let at = past_options(args)?;
    let consumed = args.get(..at)?;
    let next = args.get(at)?;
    let expands = [&cmd.glob, &cmd.open]
        .iter()
        .any(|flags| flags.get(at + 1) == Some(&true));
    let command = !next.is_empty()
        && !expands
        && !next.contains('$')
        && !next.starts_with(['-', '~'])
        && !assignment(next)
        && !read_by_its_head(cmd.words.get(at + 1..)?)
        && !hands_on_text(&without(cmd, at + 1));
    (command && consumed.iter().all(|word| plain(word))).then_some(at + 1)
}

pub(crate) fn behind_waits(cmd: &Command) -> Command {
    let mut found = cmd.clone();
    for _ in 0..WRAPS_MOST {
        let Some(at) = waited(&found) else {
            break;
        };
        found = without(&found, at);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(cases: &[(&str, &str)]) {
        for (command, inner) in cases {
            let words: Vec<String> = command.split(' ').map(str::to_string).collect();
            let flags = vec![false; words.len()];
            let found = strip(&Command {
                words,
                glob: flags.clone(),
                open: flags,
                ..Command::default()
            });
            let unread = if found.unread { "?" } else { "" };
            let moved = found.moved.map(|to| format!("@{to}")).unwrap_or_default();
            let read = found.cmd.words.join(" ") + unread + &moved;
            assert_eq!(read, *inner, "{command}");
            assert_eq!(found.cmd.glob.len(), found.cmd.words.len(), "{command}");
        }
    }

    #[test]
    fn a_wrapper_with_its_options_is_taken_off() {
        all(&[
            ("ls -la", "ls -la"),
            ("timeout --signal=KILL -k 1 5 ls", "ls"),
            ("timeout --kill-after 1 5 ls", "ls"),
            ("nice -n 5 nohup ls", "ls"),
            ("nice --adjustment=5 ls", "ls"),
            ("/usr/bin/time -o out ls", "ls"),
            ("time -p ls", "ls"),
            ("arch -x86_64 ls", "ls"),
            ("arch", "arch"),
            ("xcrun --sdk macosx ls", "ls"),
            ("env -u A B=1 ls", "ls"),
            ("env - ls", "ls"),
            ("env -C sub ls", "ls@sub"),
            ("env --chdir=sub ls", "ls@sub"),
            ("env -Csub ls", "ls@sub"),
            ("env -C sub -C more ls", "ls@"),
            ("env -S ls", "ls?"),
            ("env", "env"),
            ("xargs -I {} -n 1 ls {}", "ls {}"),
            ("command -v ls", ""),
            ("exec -a x ls", "ls"),
            ("caffeinate -i -t 5 ls", "ls"),
        ]);
    }

    #[test]
    fn a_tool_that_runs_a_command_is_taken_off_too() {
        all(&[
            ("poetry run ls -a", "ls -a"),
            ("poetry install", "poetry install"),
            ("pipenv run python3 x.py", "python3 x.py"),
            ("bundle exec rake", "rake"),
            ("bundle install", "bundle install"),
            ("npm exec -- ls -a", "ls -a"),
            ("npm x --package=y ls", "ls"),
            ("npm run x", "npm run x"),
            ("npm exec -c ls", "ls?"),
            ("npx --yes tsx x.ts", "tsx x.ts"),
            ("npx -c ls", "ls?"),
            ("pnpm exec ls", "ls"),
            ("mise x -- ls", "ls"),
            ("direnv exec . ls", "ls"),
            ("uv run ls", "ls"),
            ("uv run --with x --python 3.12 python x.py", "python x.py"),
            ("uv run x.py -a", "python3 x.py -a"),
            ("uv run --directory sub x.py", "python3 x.py@sub"),
            ("uv run -m x.y -a", "python3 -m x.y -a"),
            ("uv run --script x -a", "python3 x -a"),
            ("uv run -", "python3 -"),
            ("uv pip install x", "uv pip install x"),
            ("uv run", ""),
        ]);
    }
}
