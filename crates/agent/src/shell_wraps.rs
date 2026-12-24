use crate::auto_shell::name_of;
use crate::shell_split::{assignment, Command};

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

#[derive(Clone, Debug, Default)]
pub(crate) struct Bare {
    pub cmd: Command,
    pub before: Vec<String>,
    pub elsewhere: bool,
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

fn env_words(args: &[String], found: &mut Bare) -> Option<usize> {
    let valued = ["-u", "-C", "-P", "--unset", "--chdir"];
    let mut from = 0;
    loop {
        let more = options(&args[from..], &valued);
        let own = &args[from..from + more];
        found.unread |= own
            .iter()
            .any(|arg| arg.starts_with("-S") || arg.starts_with("--split-string"));
        found.elsewhere |= own
            .iter()
            .any(|arg| arg.starts_with("-C") || arg.starts_with("--chdir"));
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
        _ => return None,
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
        found.before.push(name);
        found.before.extend(found.cmd.words[1..cut].iter().cloned());
        found.cmd = without(&found.cmd, cut);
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
