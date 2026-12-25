use crate::auto_review::INPUT_MAX;
use crate::auto_shell::{name_of, SHELLS};
use crate::shell_dirs::{Dirs, Folders};
use crate::shell_known::{keeps_mktemp, Known};
use crate::shell_programs::PRELOAD_VARS;
use crate::shell_reader::{flatten, Flat, Input, INPUT, MAX_DEPTH, MAX_STEPS, OWN};
use crate::shell_split::{split, Command, Join};
use crate::shell_values::{Values, BYTES_MADE_MOST, WORDS_MADE_MOST};
use crate::shell_wraps::{strip, without, KEYWORDS};
use std::path::{Path, PathBuf};

pub(crate) use crate::shell_reader::{READS, WRITES};

const HARMLESS: &[&str] = &["for", "select", "case", "in"];
const SPREADS: &[&str] = &["xargs", "find", "parallel", "fd", "fdfind"];
const EACH: &[&str] = &["-exec", "-execdir", "-ok", "-okdir"];
const FD_EACH: &[&str] = &["-x", "-X", "--exec", "--exec-batch"];

pub(crate) struct Step {
    pub cmd: Command,
    pub dir: Option<PathBuf>,
    pub input: Option<Input>,
    pub many: bool,
    pub piped: bool,
    pub nested: bool,
    pub hidden: bool,
    pub before: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Out {
    pub steps: Vec<Step>,
    pub odd: bool,
    pub loops: bool,
}

struct Found {
    cmd: Command,
    elsewhere: bool,
}

fn found_commands(name: &str, cmd: &Command) -> Vec<Found> {
    let starts = match name {
        "find" => EACH,
        "fd" | "fdfind" => FD_EACH,
        _ => return Vec::new(),
    };
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(word) = cmd.words.get(i) {
        if starts.contains(&word.as_str()) {
            let end = (i + 1..cmd.words.len())
                .find(|&j| matches!(cmd.words[j].as_str(), ";" | "+"))
                .unwrap_or(cmd.words.len());
            let mut inner = without(cmd, i + 1);
            let most = end - i - 1;
            inner.words.truncate(most);
            inner.glob.truncate(most);
            inner.open.truncate(most);
            inner.filled.truncate(most);
            out.push(Found {
                cmd: inner,
                elsewhere: word.ends_with("dir"),
            });
            i = end;
        }
        i += 1;
    }
    out
}

enum Runs<'a> {
    Text(&'a str, &'a [String]),
    File,
    Input,
}

fn shell_of(args: &[String]) -> Runs<'_> {
    let (mut text, mut input) = (false, false);
    let mut i = 0;
    while let Some(arg) = args.get(i) {
        i += 1;
        if arg == "--" || arg == "-" {
            break;
        }
        if let Some(long) = arg.strip_prefix("--") {
            i += usize::from(matches!(long, "rcfile" | "init-file"));
            continue;
        }
        let Some(letters) = arg.strip_prefix(['-', '+']) else {
            i -= 1;
            break;
        };
        text |= arg.starts_with('-') && letters.contains('c');
        input |= letters.contains('s');
        i += letters.matches(['o', 'O']).count();
    }
    let rest = args.get(i..).unwrap_or(&[]);
    match rest.split_first() {
        Some((script, words)) if text => Runs::Text(script, words),
        Some(_) if !input => Runs::File,
        _ => Runs::Input,
    }
}

fn kept_scripts(cmd: &Command) -> Vec<&str> {
    let Some((head, args)) = cmd.words.split_first() else {
        return Vec::new();
    };
    match name_of(head).as_str() {
        "trap" => args
            .iter()
            .find(|arg| *arg != "--")
            .filter(|arg| !arg.starts_with('-'))
            .map(String::as_str)
            .into_iter()
            .collect(),
        "alias" => args
            .iter()
            .filter_map(|arg| arg.split_once('=').map(|(_, script)| script))
            .collect(),
        _ => Vec::new(),
    }
}

fn take_input(cmd: &mut Command, flat: &Flat) -> Option<Input> {
    let at = cmd.words.iter().position(|w| w.starts_with(INPUT))?;
    let slot = cmd.words[at][INPUT.len()..].parse::<usize>().ok()?;
    let drop_word = |cmd: &mut Command| {
        if at < cmd.glob.len() {
            cmd.glob.remove(at);
        }
        if at < cmd.filled.len() {
            cmd.filled.remove(at);
        }
        (at < cmd.words.len()).then(|| cmd.words.remove(at))
    };
    drop_word(cmd);
    let mut input = flat.inputs.get(slot).cloned()?;
    if input.word {
        input.live = cmd.filled.get(at) == Some(&true);
        input.body = drop_word(cmd);
    }
    Some(input)
}

struct Look<'a> {
    flat: &'a Flat,
    here: &'a Dirs,
    many: bool,
    piped: bool,
    hidden: bool,
    temps: bool,
    depth: usize,
}

struct Text<'a> {
    text: &'a str,
    args: &'a [String],
    many: bool,
    filled: bool,
    hidden: bool,
    temps: bool,
    depth: usize,
}

fn preloads(
    cmd: &Command,
    before: &[String],
    many: bool,
    here: &Dirs,
    out: &mut Out,
) -> Option<()> {
    let loads = |set: &&String| {
        set.split_once('=')
            .is_some_and(|(name, _)| PRELOAD_VARS.contains(&name))
    };
    let env: Vec<String> = cmd.env.iter().filter(loads).cloned().collect();
    if env.is_empty() {
        return Some(());
    }
    for dir in here.each() {
        if out.steps.len() >= MAX_STEPS {
            return None;
        }
        out.steps.push(Step {
            cmd: Command {
                env: env.clone(),
                ..Command::default()
            },
            dir: dir.clone(),
            input: None,
            many,
            piped: false,
            nested: true,
            hidden: false,
            before: before.to_vec(),
        });
    }
    Some(())
}

pub(crate) fn spread_by_xargs(before: &[String]) -> bool {
    before.iter().any(|word| name_of(word) == "xargs")
}

fn add(mut cmd: Command, look: &Look, out: &mut Out) -> Option<()> {
    if look.depth > MAX_DEPTH {
        return None;
    }
    let input = take_input(&mut cmd, look.flat);
    let spreads = |word: &String| SPREADS.contains(&name_of(word).as_str());
    let many = look.many || cmd.words.iter().any(spreads);
    let bare = strip(&cmd);
    if bare.unread {
        return None;
    }
    let cmd = bare.cmd;
    let head = cmd.words.first().map(String::as_str).unwrap_or("");
    let mark = head.starts_with(OWN) && !matches!(head, WRITES | READS);
    if mark || HARMLESS.contains(&head) {
        out.loops |= matches!(head, "for" | "select" | "in");
        return Some(());
    }
    let unknown = Dirs::unknown();
    let moved = bare.moved.as_ref().map(|to| look.here.moved(to));
    let here = moved.as_ref().unwrap_or(look.here);
    let name = name_of(head);
    for script in kept_scripts(&cmd) {
        let filled = cmd.filled.contains(&true);
        let text = Text {
            text: script,
            args: &[],
            many,
            filled,
            hidden: look.hidden || filled && script.contains('$'),
            temps: look.temps,
            depth: look.depth + 1,
        };
        collect(text, &here.and(&unknown), out)?;
    }
    if SHELLS.contains(&name.as_str()) {
        let runs = shell_of(cmd.words.get(1..).unwrap_or(&[]));
        let given = input.as_ref().and_then(|input| input.body.as_deref());
        let script = match runs {
            Runs::Text(text, _) if text.starts_with('$') && !text.contains([' ', '\t', '\n']) => {
                return None;
            }
            Runs::Text(text, args) => {
                let at = cmd.words.iter().position(|word| word == text);
                let filled = at.and_then(|at| cmd.filled.get(at)) == Some(&true);
                Some((text, args, filled))
            }
            Runs::Input => {
                let live = input.as_ref().is_some_and(|input| input.live);
                given.map(|text| (text, &[][..], live))
            }
            Runs::File => None,
        };
        if let Some((text, args, filled)) = script {
            preloads(&cmd, &bare.before, many, here, out)?;
            let given = many && (text.contains("{}") || spread_by_xargs(&bare.before));
            let text = Text {
                text,
                args,
                many,
                filled,
                hidden: look.hidden || given || filled && text.contains(['$', '`']),
                temps: look.temps,
                depth: look.depth + 1,
            };
            return collect(text, here, out);
        }
    }
    for found in found_commands(&name, &cmd) {
        let look = Look {
            here: if found.elsewhere { &unknown } else { here },
            many: true,
            depth: look.depth + 1,
            ..*look
        };
        add(found.cmd, &look, out)?;
    }
    let nothing = cmd.words.is_empty() && cmd.env.is_empty() && input.is_none();
    let keyword = |word: &String| KEYWORDS.contains(&word.as_str());
    if nothing && bare.before.iter().all(keyword) {
        return Some(());
    }
    for dir in here.each() {
        if out.steps.len() >= MAX_STEPS {
            return None;
        }
        out.steps.push(Step {
            cmd: cmd.clone(),
            dir: dir.clone(),
            input: input.clone(),
            many,
            piped: look.piped,
            nested: look.depth > 0,
            hidden: look.hidden,
            before: bare.before.clone(),
        });
    }
    Some(())
}

fn collect(given: Text, from: &Dirs, out: &mut Out) -> Option<()> {
    let mut flat = Flat::with(given.args);
    flatten(given.text, &mut flat, given.depth)?;
    let values = Values::of(&flat)?;
    out.odd |= flat.odd;
    let mut room = WORDS_MADE_MOST;
    let mut bytes = BYTES_MADE_MOST;
    let lost = given.text.contains("CDPATH");
    let still = flat.texts.len() == 1;
    let temps = given.temps && !given.filled && keeps_mktemp(given.text, &flat, &values);
    let mut seen = from.clone();
    for (nth, text) in flat.texts.iter().enumerate() {
        let parsed = split(text);
        let known = match nth {
            0 if !given.filled => Known::of(&flat, &values, &parsed, temps),
            _ => Known::default(),
        };
        let mut folders = Folders::new(&seen, &parsed.commands, lost, still);
        for (at, raw) in parsed.commands.iter().enumerate() {
            let redirect = folders.redirect(raw);
            let here = if redirect {
                let mut after = parsed.commands[at..].iter();
                folders.of_redirect(after.find(|cmd| !folders.redirect(cmd)))
            } else {
                folders.enter(raw)
            };
            let mut before = parsed.commands[..at].iter().enumerate().rev();
            let fed = before.find(|(_, cmd)| !folders.redirect(cmd));
            let look = Look {
                flat: &flat,
                here: &here,
                many: given.many,
                piped: fed.is_some_and(|(at, _)| parsed.joins[at] == Join::Pipe),
                hidden: given.hidden,
                temps,
                depth: given.depth,
            };
            let filled = given.filled.then(|| raw.all_filled());
            let known = known.words(raw, at);
            let readings = values.readings(filled.as_ref().unwrap_or(raw), &here, &known);
            room = room.checked_sub(readings.iter().map(|cmd| cmd.words.len()).sum())?;
            bytes = bytes.checked_sub(readings.iter().map(Command::size).sum())?;
            for cmd in &readings {
                let bare = strip(cmd).cmd;
                kept_scripts(&bare)
                    .iter()
                    .for_each(|script| folders.kept_script(script));
                add(cmd.clone(), &look, out)?;
            }
            if !redirect {
                folders.leave(&readings, &here, parsed.joins[at]);
            }
        }
        seen = seen.and(&folders.seen());
    }
    out.odd |= values.capped();
    Some(())
}

pub(crate) fn read(command: &str, folder: Option<&Path>) -> Option<Out> {
    if command.chars().count() > INPUT_MAX {
        return None;
    }
    let mut out = Out::default();
    let text = Text {
        text: command,
        args: &[],
        many: false,
        filled: false,
        hidden: false,
        temps: true,
        depth: 0,
    };
    collect(text, &Dirs::one(folder), &mut out)?;
    Some(out)
}

pub(crate) fn steps(command: &str, folder: Option<&Path>) -> Option<Vec<Step>> {
    read(command, folder).map(|out| out.steps)
}

#[cfg(all(test, unix))]
#[path = "shell_loose_tests.rs"]
mod tests;
