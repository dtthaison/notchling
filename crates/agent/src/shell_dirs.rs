use crate::auto_shell::name_of;
use crate::shell_paths::unclear;
use crate::shell_reader::{BEHIND, CLOSE, DEFINES, NOTHING, OPEN, READS, WRITES};
use crate::shell_split::{Command, Join};
use crate::shell_wraps::strip;
use crate::tools::paths::{lexical, taken};
use std::path::{Path, PathBuf};

const MOST: usize = 6;
const MOVES: &[&str] = &["cd", "chdir", "pushd", "popd"];
const SETS_HOW: &[&str] = &["shopt", "setopt", "unsetopt", "emulate"];
const IN_THIS_SHELL: &[&str] = &["command", "builtin", "time", "-p", "--"];
const KEEPS_FOLDERS: &[&str] = &[
    ":", "[", "[[", "basename", "cat", "cd", "cmp", "cut", "date", "declare", "df", "diff",
    "dirname", "du", "echo", "egrep", "exit", "export", "false", "fgrep", "file", "grep", "head",
    "jq", "local", "ls", "mkdir", "popd", "printf", "pushd", "pwd", "read", "readlink", "readonly",
    "realpath", "return", "rg", "set", "shift", "sleep", "sort", "stat", "tail", "test", "tr",
    "true", "type", "typeset", "uniq", "unset", "wait", "wc", "which",
];

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Dirs(Vec<Option<PathBuf>>);

impl Dirs {
    pub fn one(dir: Option<&Path>) -> Dirs {
        Dirs(vec![dir.map(Path::to_path_buf)])
    }

    pub fn unknown() -> Dirs {
        Dirs(vec![None])
    }

    pub fn each(&self) -> &[Option<PathBuf>] {
        &self.0
    }

    fn put(&mut self, dir: Option<PathBuf>) {
        if self.0.contains(&dir) {
            return;
        }
        if self.0.len() < MOST {
            self.0.push(dir);
        } else if !self.0.contains(&None) {
            self.0.push(None);
        }
    }

    pub fn moved(&self, given: &str) -> Dirs {
        let known = !given.is_empty() && !given.contains(['$', '~', '*', '?', '[']);
        let mut to = Dirs::default();
        for dir in &self.0 {
            let dir = match dir {
                _ if Path::new(given).is_absolute() => Some(Path::new("/")),
                dir => dir.as_deref(),
            };
            to.put(dir.filter(|_| known).map(|dir| taken(&dir.join(given))));
        }
        to
    }

    pub fn add(&mut self, other: &Dirs) {
        other.0.iter().for_each(|dir| self.put(dir.clone()));
    }

    pub fn and(&self, other: &Dirs) -> Dirs {
        let mut all = self.clone();
        all.add(other);
        all
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    Group,
    Apart,
    Branch,
    Loop,
    Choice,
}

pub(crate) enum Mark {
    Open(Kind),
    Names(Kind),
    Close(Kind),
    Next,
    Body,
    Defines,
    Turns,
}

fn mark(words: &[String]) -> Option<Mark> {
    Some(match words.first()?.as_str() {
        OPEN => Mark::Open(Kind::Apart),
        CLOSE => Mark::Close(Kind::Apart),
        "{" => Mark::Open(Kind::Group),
        "}" => Mark::Close(Kind::Group),
        "if" => Mark::Open(Kind::Branch),
        "fi" => Mark::Close(Kind::Branch),
        "while" | "until" => Mark::Open(Kind::Loop),
        "for" | "select" => Mark::Names(Kind::Loop),
        "done" => Mark::Close(Kind::Loop),
        "case" => Mark::Names(Kind::Choice),
        "esac" => Mark::Close(Kind::Choice),
        "then" | "elif" | "else" | "do" | "time" => Mark::Next,
        "function" => Mark::Defines,
        "coproc" => Mark::Body,
        "!" => Mark::Turns,
        _ => return None,
    })
}

pub(crate) fn next_mark(words: &[String]) -> Option<(Mark, &[String])> {
    let found = mark(words)?;
    let used = match found {
        Mark::Names(_) | Mark::Close(_) => words.len(),
        Mark::Defines => 2.min(words.len()),
        _ => 1,
    };
    Some((found, &words[used..]))
}

fn moves(cmd: &Command) -> bool {
    let bare = strip(cmd).cmd;
    let head = bare.words.first();
    head.is_some_and(|head| MOVES.contains(&name_of(head).as_str()))
}

fn moving_loops(commands: &[Command]) -> Vec<bool> {
    let mut moving = Vec::new();
    let mut open: Vec<(Kind, usize)> = Vec::new();
    for cmd in commands {
        let mut words = &cmd.words[..];
        while let Some((found, rest)) = next_mark(words) {
            words = rest;
            match found {
                Mark::Open(kind) | Mark::Names(kind) => {
                    open.push((kind, moving.len()));
                    if kind == Kind::Loop {
                        moving.push(false);
                    }
                }
                Mark::Close(kind) if open.last().is_some_and(|(top, _)| *top == kind) => {
                    open.pop();
                }
                _ => {}
            }
        }
        if moves(cmd) {
            let inside = open
                .iter()
                .rev()
                .take_while(|(kind, _)| *kind != Kind::Apart);
            for (_, at) in inside.filter(|(kind, _)| *kind == Kind::Loop) {
                moving[*at] = true;
            }
        }
    }
    moving
}

#[derive(Clone, Debug)]
struct List {
    start: Dirs,
    before: Dirs,
    ok: Dirs,
    bad: Dirs,
    entry: Join,
    pipe: Option<Dirs>,
    spilled: Dirs,
    grows: bool,
}

impl List {
    fn from(start: Dirs, grows: bool) -> List {
        List {
            before: start.clone(),
            start,
            ok: Dirs::default(),
            bad: Dirs::default(),
            entry: Join::End,
            pipe: None,
            spilled: Dirs::default(),
            grows,
        }
    }

    fn here(&self) -> Dirs {
        if let Some(dirs) = &self.pipe {
            return dirs.clone();
        }
        match self.entry {
            Join::And => self.ok.clone(),
            Join::Or => self.bad.clone(),
            Join::End | Join::Pipe => self.start.clone(),
        }
    }

    fn end(&self) -> Dirs {
        self.start.and(&self.ok).and(&self.bad)
    }

    fn done(&mut self, here: &Dirs, mut ok: Dirs, mut bad: Dirs, join: Join) {
        if self.pipe.is_some() || join == Join::Pipe {
            self.spilled = self.spilled.and(here).and(&ok).and(&bad);
            if join == Join::Pipe {
                self.pipe = Some(here.clone());
                return;
            }
            self.pipe = None;
            ok = std::mem::take(&mut self.spilled);
            bad = ok.clone();
        }
        match self.entry {
            Join::And => {
                self.ok = ok;
                self.bad.add(&bad);
            }
            Join::Or => {
                self.bad = bad;
                self.ok.add(&ok);
            }
            Join::End | Join::Pipe => {
                self.ok = ok;
                self.bad = bad;
            }
        }
        self.entry = join;
        if join == Join::End {
            let next = self.ok.and(&self.bad);
            let next = if self.grows {
                self.start.and(&next)
            } else {
                next
            };
            self.before = std::mem::replace(&mut self.start, next);
        }
    }
}

struct Frame {
    kind: Kind,
    outer: Dirs,
    list: List,
    around: bool,
}

pub(crate) struct Folders {
    list: List,
    frames: Vec<Frame>,
    seen: Dirs,
    loops: std::vec::IntoIter<bool>,
    still: bool,
    defines: bool,
    body: bool,
    lost: bool,
    closed: Option<(Dirs, Dirs)>,
    empty: bool,
    either: bool,
}

impl Folders {
    pub fn new(start: &Dirs, commands: &[Command], lost: bool, still: bool) -> Folders {
        Folders {
            list: List::from(start.clone(), false),
            frames: Vec::new(),
            seen: start.clone(),
            loops: moving_loops(commands).into_iter(),
            still,
            defines: false,
            body: false,
            lost,
            closed: None,
            empty: false,
            either: false,
        }
    }

    pub fn seen(&self) -> Dirs {
        self.seen.and(&self.list.end())
    }

    fn here(&self) -> Dirs {
        let mut here = self.list.here();
        if here.each().is_empty() {
            here = self.seen.clone();
        }
        if self.lost {
            here.put(None);
        }
        here
    }

    fn open(&mut self, kind: Kind) {
        let outer = self.here();
        let mut start = outer.clone();
        if kind == Kind::Loop && self.loops.next().unwrap_or(true) {
            start.put(None);
        }
        let grows = matches!(kind, Kind::Branch | Kind::Loop | Kind::Choice);
        let list = std::mem::replace(&mut self.list, List::from(start, grows));
        let around = grows || std::mem::take(&mut self.body);
        self.frames.push(Frame {
            kind,
            outer,
            list,
            around,
        });
    }

    fn close(&mut self, kind: Kind) {
        let top = self.frames.last().map(|frame| frame.kind);
        if kind == Kind::Apart && top == Some(Kind::Choice) {
            return;
        }
        let Some(frame) = self.frames.pop().filter(|frame| frame.kind == kind) else {
            self.lost = true;
            return;
        };
        let inner = self.list.end();
        self.seen.add(&inner);
        self.list = frame.list;
        let left = match kind {
            Kind::Apart => frame.outer.clone(),
            _ if frame.around => frame.outer.and(&inner),
            _ => inner,
        };
        self.closed = Some((frame.outer, left));
    }

    pub fn redirect(&self, cmd: &Command) -> bool {
        let head = cmd.words.first().map(String::as_str);
        matches!(head, Some(WRITES | READS))
    }

    pub fn of_redirect(&self, before: Option<&Command>) -> Dirs {
        let closes = before.is_some_and(|cmd| matches!(mark(&cmd.words), Some(Mark::Close(_))));
        match self.frames.last().filter(|_| closes) {
            Some(frame) => self.here().and(&frame.outer),
            None => self.here(),
        }
    }

    pub fn enter(&mut self, cmd: &Command) -> Dirs {
        self.closed = None;
        self.either = false;
        let mut words = &cmd.words[..];
        while let Some((found, rest)) = next_mark(words) {
            words = rest;
            match found {
                Mark::Open(kind) | Mark::Names(kind) => self.open(kind),
                Mark::Close(kind) => self.close(kind),
                Mark::Next => {}
                Mark::Turns => self.either = true,
                Mark::Body => {
                    self.body = true;
                    self.either = true;
                }
                Mark::Defines => {
                    self.body = true;
                    self.defines = true;
                }
            }
        }
        match words.first().map(String::as_str) {
            Some(BEHIND) => {
                let before = self.list.before.clone();
                self.list.start.add(&before);
                words = &[];
            }
            Some(DEFINES) => {
                self.body = true;
                self.defines = true;
                words = &[];
            }
            Some(NOTHING) => words = &[],
            _ => {}
        }
        self.empty = words.is_empty() && cmd.env.is_empty();
        if !words.is_empty() {
            self.body = false;
        }
        let here = self.here();
        self.seen.add(&here);
        here
    }

    fn target(&self, cmd: &Command, here: &Dirs) -> (Dirs, Dirs) {
        let args = cmd.words.iter().skip(1);
        let args: Vec<&String> = args.filter(|arg| *arg != "--" && *arg != "-L").collect();
        let [given] = args[..] else {
            return (Dirs::unknown(), here.clone());
        };
        if given.is_empty() || given.starts_with(['-', '~', '+']) || unclear(cmd, given) {
            return (Dirs::unknown(), here.clone());
        }
        let (mut ok, mut bad) = (Dirs::default(), Dirs::default());
        let looping = self.frames.iter().any(|frame| frame.kind == Kind::Loop);
        for dir in here.each() {
            let to = match dir {
                _ if Path::new(given).is_absolute() => PathBuf::from(given),
                Some(dir) => dir.join(given),
                None => {
                    ok.put(None);
                    bad.put(None);
                    continue;
                }
            };
            let named = lexical(&to);
            let there = to.join(".").is_dir() && named.join(".").is_dir();
            if !there && given.contains("..") {
                ok.put(None);
            }
            if !there || looping || !self.still {
                bad.put(dir.clone());
            }
            ok.put(Some(named));
        }
        (ok, bad)
    }

    fn result(&mut self, cmd: &Command, here: &Dirs) -> (Dirs, Dirs) {
        let stripped = strip(cmd);
        let cmd = &stripped.cmd;
        let args = cmd.words.get(1..).unwrap_or(&[]);
        let name = cmd.words.first().map(|head| name_of(head));
        let name = name.as_deref().unwrap_or("");
        self.lost |= SETS_HOW.contains(&name)
            || name == "set" && args.iter().any(|arg| arg.contains(['P', 'y']));
        let (mut ok, mut bad) = match name {
            "exit" | "return" => (Dirs::default(), Dirs::default()),
            "popd" => (Dirs::unknown(), here.clone()),
            _ if MOVES.contains(&name) => self.target(cmd, here),
            _ => (here.clone(), here.clone()),
        };
        let again = stripped.before.iter().any(|word| word == "repeat");
        self.lost |= (self.defines || again) && MOVES.contains(&name);
        self.still &= name.is_empty() || KEEPS_FOLDERS.contains(&name);
        let keyword = |word: &String| mark(std::slice::from_ref(word)).is_some();
        let known = |word: &String| IN_THIS_SHELL.contains(&word.as_str()) || keyword(word);
        if self.either || !stripped.before.iter().all(known) {
            ok = here.and(&ok).and(&bad);
            bad = ok.clone();
        }
        (ok, bad)
    }

    pub fn leave(&mut self, readings: &[Command], here: &Dirs, join: Join) {
        if let Some((outer, left)) = self.closed.take() {
            self.list.done(&outer, left.clone(), left, join);
        } else if !self.empty {
            let (mut ok, mut bad) = (Dirs::default(), Dirs::default());
            for cmd in readings {
                let (well, badly) = self.result(cmd, here);
                ok.add(&well);
                bad.add(&badly);
            }
            self.list.done(here, ok, bad, join);
        }
        let end = self.list.end();
        self.seen.add(&end);
    }

    pub fn kept_script(&mut self, script: &str) {
        self.lost |= MOVES.iter().any(|name| script.contains(name));
    }
}
