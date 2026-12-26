use crate::auto_shell::name_of;
use crate::shell_changes::{tokens, Changes};
use crate::shell_dirs::{next_mark, Kind, Mark};
use crate::shell_paths::GLOBS;
use crate::shell_reader::{Flat, BEHIND, READS, TEMP, WRITES};
use crate::shell_split::{Command, Join, Split};
use crate::shell_values::{named_in, Values};
use std::collections::BTreeMap;
use std::ops::Range;

pub(crate) const MAKES_TEMP: &str = "mktemp";
const DECIDES_TEMP: &[&str] = &["IFS", "PATH", "TMPDIR", MAKES_TEMP];
const TEMP_ROOTS: &[&str] = &[
    "/tmp",
    "/var/tmp",
    "/var/folders",
    "/private/tmp",
    "/private/var/tmp",
    "/private/var/folders",
];
const SET_BY_THE_SHELL: &[&str] = &[
    "_",
    "CDPATH",
    "COPROC",
    "DIRSTACK",
    "EPOCHREALTIME",
    "EPOCHSECONDS",
    "EUID",
    "FUNCNAME",
    "GROUPS",
    "HISTCMD",
    "HOME",
    "IFS",
    "LINENO",
    "MAPFILE",
    "OLDPWD",
    "OPTARG",
    "OPTERR",
    "OPTIND",
    "PATH",
    "PIPESTATUS",
    "PPID",
    "PWD",
    "RANDOM",
    "REPLY",
    "SECONDS",
    "SHELLOPTS",
    "SRANDOM",
    "TMPDIR",
    "UID",
];

#[derive(Default)]
pub(crate) struct Known {
    seen_in: BTreeMap<String, Range<usize>>,
}

fn in_a_temp_folder(path: &str) -> bool {
    let below = |root: &&str| {
        let rest = path.strip_prefix(*root);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    !path.split('/').any(|part| part == "..") && TEMP_ROOTS.iter().any(below)
}

pub(crate) fn makes_temp(body: &str) -> bool {
    let odd = |c: char| !c.is_ascii_alphanumeric() && !" ._-/=\"${}:".contains(c);
    if body.contains(odd) {
        return false;
    }
    let body = ["${TMPDIR:-/tmp}", "${TMPDIR}", "$TMPDIR", "\""]
        .iter()
        .zip(["/tmp", "/tmp", "/tmp", ""])
        .fold(body.to_string(), |body, (from, to)| body.replace(from, to));
    let mut words = body.split(' ').filter(|word| !word.is_empty());
    let head = words.next().unwrap_or("");
    if head != MAKES_TEMP && head != "/usr/bin/mktemp" || body.contains(['$', '{', '}']) {
        return false;
    }
    let (mut placed, mut names) = (false, Vec::new());
    while let Some(word) = words.next() {
        match word {
            "-d" | "-q" | "-dq" | "-qd" | "--directory" | "--quiet" => {}
            "-t" | "-dt" | "-qt" | "--tmpdir" => placed = true,
            "-p" if words.next().is_some_and(in_a_temp_folder) => placed = true,
            _ if word.starts_with("--suffix=") && !word.contains('/') => {}
            _ => match word.strip_prefix("--tmpdir=") {
                Some(to) if in_a_temp_folder(to) => placed = true,
                None if !word.starts_with('-') => names.push(word),
                _ => return false,
            },
        }
    }
    let fits = |name: &&str| match placed {
        true => !name.contains('/'),
        false => in_a_temp_folder(name),
    };
    names.len() <= 1 && names.iter().all(fits)
}

pub(crate) fn keeps_mktemp(text: &str, flat: &Flat, values: &Values) -> bool {
    let joined = text.replace("\\\n", "");
    let mut named = tokens(&joined)
        .filter(|token| token.name.ends_with(MAKES_TEMP))
        .peekable();
    if named.peek().is_none() || !named.all(|token| token.starts_a_part()) {
        return false;
    }
    let changes = Changes::of(flat, values);
    DECIDES_TEMP.iter().all(|name| changes.never(name))
}

fn plain(value: &str) -> bool {
    let odd = |c: char| c.is_control() || "$`\\~{}".contains(c) || GLOBS.contains(&c);
    !value.is_empty() && !value.contains(odd)
}

fn redirect(cmd: &Command) -> bool {
    let head = cmd.words.first().map(String::as_str);
    matches!(head, Some(WRITES | READS))
}

fn levels(commands: &[Command]) -> Option<Vec<usize>> {
    let mut open: Vec<Kind> = Vec::new();
    let mut levels = Vec::with_capacity(commands.len());
    for cmd in commands {
        let mut words = &cmd.words[..];
        while let Some((found, rest)) = next_mark(words) {
            words = rest;
            match found {
                Mark::Open(kind) | Mark::Names(kind) => open.push(kind),
                Mark::Close(Kind::Apart) if open.last() == Some(&Kind::Choice) => {}
                Mark::Close(kind) => {
                    open.pop().filter(|top| *top == kind)?;
                }
                _ => {}
            }
        }
        levels.push(open.len());
    }
    open.is_empty().then_some(levels)
}

struct Line<'a> {
    commands: &'a [Command],
    joins: &'a [Join],
    levels: Vec<usize>,
    chains: Vec<usize>,
    behind: Vec<bool>,
}

impl<'a> Line<'a> {
    fn of(parsed: &'a Split) -> Option<Line<'a>> {
        let commands = &parsed.commands[..];
        let joins = &parsed.joins[..];
        let levels = levels(commands)?;
        let mut chains = vec![0; commands.len()];
        let mut behind = vec![false; commands.len()];
        let (mut chain, mut waits) = (None, false);
        for at in (0..commands.len())
            .rev()
            .filter(|at| !redirect(&commands[*at]))
        {
            let join = *joins.get(at)?;
            if join == Join::End && levels[at] == 0 {
                let next = commands.get(at + 1).and_then(|cmd| cmd.words.first());
                waits = next.is_some_and(|head| head == BEHIND);
            }
            chain = Some(chain.filter(|_| join == Join::And).unwrap_or(at));
            chains[at] = chain?;
            behind[at] = waits;
        }
        Some(Line {
            commands,
            joins,
            levels,
            chains,
            behind,
        })
    }

    fn after_a_set(&self, at: usize, from: Join) -> Option<Range<usize>> {
        let apart = self.joins[at] == Join::Pipe || self.behind[at];
        match from {
            _ if apart => None,
            Join::End => Some(at + 1..self.commands.len()),
            Join::And => Some(at + 1..self.chains[at] + 1),
            Join::Or | Join::Pipe => None,
        }
    }

    fn body(&self, at: usize) -> Option<Range<usize>> {
        let cmd = &self.commands[at];
        let words = cmd.words.get(3..).filter(|words| !words.is_empty())?;
        let each = cmd.words[0] == "for" && cmd.words[2] == "in";
        if !each || !words.iter().all(|word| plain(word)) {
            return None;
        }
        let done = (at + 1..self.commands.len()).find(|&next| self.levels[next] == 0)?;
        let inside = (at + 1..done).rev();
        let last = inside.clone().find(|&at| !redirect(&self.commands[at]))?;
        Some(at + 1..last + 1)
    }

    fn sets(&self) -> Vec<(&'a str, &'a str, Range<usize>)> {
        let mut found = Vec::new();
        let (mut from, mut level) = (Join::End, 0);
        for (at, cmd) in self.commands.iter().enumerate() {
            if redirect(cmd) {
                continue;
            }
            let (came, top) = (from, level == 0);
            from = self.joins[at];
            level = self.levels[at];
            if !top {
                continue;
            }
            if let Some(range) = self.body(at) {
                found.push((cmd.words[1].as_str(), "", range));
            }
            let set = cmd.env.iter().filter(|_| cmd.words.is_empty());
            for (name, value) in set.filter_map(|set| set.split_once('=')) {
                let shown = value == TEMP || plain(value);
                let range = self.after_a_set(at, came).filter(|_| shown);
                found.extend(range.map(|range| (name, value, range)));
            }
        }
        found
    }
}

impl Known {
    pub fn of(flat: &Flat, values: &Values, parsed: &Split, temps: bool) -> Known {
        let sets = Line::of(parsed).map_or_else(Vec::new, |line| line.sets());
        if sets.is_empty() {
            return Known::default();
        }
        let changes = Changes::of(flat, values);
        let own = |name: &str| SET_BY_THE_SHELL.contains(&name) || name.starts_with("BASH");
        let sets = sets.into_iter().filter(|(name, value, _)| {
            changes.once(name) && !own(name) && (*value != TEMP || temps)
        });
        Known {
            seen_in: sets
                .map(|(name, _, range)| (name.to_string(), range))
                .collect(),
        }
    }

    pub fn words(&self, cmd: &Command, at: usize) -> Vec<bool> {
        if self.seen_in.is_empty() {
            return Vec::new();
        }
        let known = |name: &str| {
            self.seen_in
                .get(name)
                .is_some_and(|seen| seen.contains(&at))
        };
        let whole = |word: &String| word.contains('$') && named_in(word).all(known);
        cmd.words.iter().map(whole).collect()
    }
}

pub(crate) fn is_for(cmd: &Command) -> bool {
    let head = cmd.words.first();
    head.is_some_and(|head| matches!(name_of(head).as_str(), "for" | "select"))
}
