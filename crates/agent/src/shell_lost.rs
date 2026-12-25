use crate::auto_hard_ask::forms;
use crate::auto_shell::name_of;
use crate::shell_confined::{Place, REMOVERS};
use crate::shell_hard::names_the_folder_first;
use crate::shell_loose::{Step, WRITES};
use crate::shell_paths::GLOBS;
use crate::shell_reader::TEMP;
use crate::shell_writes::{covers, writes_in};
use std::path::{Path, PathBuf};

pub(crate) const LOSES: &str =
    "may throw away uncommitted work in files named by a variable or another command";
const GIT_LOSES: &[&str] = &[
    "checkout",
    "switch",
    "restore",
    "stash",
    "reset",
    "clean",
    "rm",
    "checkout-index",
    "mv",
    "read-tree",
];
const GIT_VALUED: &[&str] = &[
    "-C",
    "-c",
    "--git-dir",
    "--work-tree",
    "--namespace",
    "--super-prefix",
];
const FROM_A_FILE: &str = "--pathspec-f";
const SIZE_VALUED: &[&str] = &["-s", "-r", "--size", "--reference"];

struct Moved {
    from: PathBuf,
    to: PathBuf,
}

struct Work<'a> {
    place: &'a Place,
    confined: bool,
    made: Vec<String>,
    moved: Vec<Moved>,
}

pub(crate) fn ask(steps: &[Step], place: &Place, confined: bool) -> Option<&'static str> {
    let named = |step: &&Step| {
        let from_a_file = |word: &String| word.starts_with(FROM_A_FILE);
        let mut words = step.cmd.words.iter().zip(&step.cmd.filled);
        let unseen = words.any(|(word, filled)| *filled && !temporary(place, word));
        step.many || unseen || step.cmd.words.iter().any(from_a_file)
    };
    let mut steps_named = steps.iter().filter(named).peekable();
    steps_named.peek()?;
    let work = Work {
        place,
        confined,
        made: made_by(steps, place.folder()),
        moved: steps.iter().filter_map(moves).flatten().collect(),
    };
    steps_named.any(|step| work.loses(step)).then_some(LOSES)
}

fn made_by(steps: &[Step], folder: Option<&Path>) -> Vec<String> {
    let of = |step: &Step| {
        let dir = step.dir.as_deref();
        match step.cmd.words.split_first() {
            Some((head, to)) if head == WRITES => to.iter().flat_map(|to| forms(dir, to)).collect(),
            Some((head, _)) if matches!(name_of(head).as_str(), "mv" | "ln") => Vec::new(),
            _ => writes_in("", &step.cmd, dir, folder),
        }
    };
    steps.iter().flat_map(of).collect()
}

fn temporary(place: &Place, word: &str) -> bool {
    let leaves = |part: &str| part == ".." || part.starts_with('.') && part.contains(GLOBS);
    let inside = |part: &str| !part.contains(['/', '$']) && !leaves(part);
    word.strip_prefix(TEMP).is_some_and(|rest| {
        let made = rest.is_empty() || rest.strip_prefix('/').is_some_and(inside);
        made && place.trusts("mktemp")
    })
}

fn known(word: &str) -> bool {
    !word.is_empty() && !word.starts_with('~') && !word.contains('$') && !word.contains(GLOBS)
}

fn at(dir: Option<&Path>, word: &str) -> Option<PathBuf> {
    let path = Path::new(word);
    match dir {
        _ if !known(word) => None,
        Some(dir) => Some(dir.join(path)),
        None => path.is_absolute().then(|| path.to_path_buf()),
    }
}

fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

fn operands(args: &[String]) -> Vec<&String> {
    args.iter().filter(|arg| !arg.starts_with('-')).collect()
}

fn moves(step: &Step) -> Option<Vec<Moved>> {
    let (head, args) = step.cmd.words.split_first()?;
    if name_of(head) != "mv" || step.many || args.iter().any(|arg| names_the_folder_first(arg)) {
        return None;
    }
    let dir = step.dir.as_deref();
    let words = operands(args);
    let (into, from) = words.split_last().filter(|(_, from)| !from.is_empty())?;
    let into = at(dir, into)?;
    from.iter()
        .map(|from| {
            let from = at(dir, from)?;
            let to = match into.is_dir() {
                true => into.join(from.file_name()?),
                false => into.clone(),
            };
            Some(Moved { from, to })
        })
        .collect()
}

fn makes_a_branch(step: &Step, sub: usize) -> bool {
    let cmd = &step.cmd;
    let flag = |flags: &[bool], at: usize| flags.get(at) == Some(&true);
    let words = &cmd.words[sub + 1..];
    let [how, name, start @ ..] = words else {
        return false;
    };
    let whole = !(name.contains('$') && flag(&cmd.open, sub + 2));
    let from = start
        .iter()
        .all(|from| known(from) && !from.starts_with('-'));
    let early = (0..=sub + 1).any(|at| flag(&cmd.filled, at));
    matches!(how.as_str(), "-b" | "-c" | "--create")
        && start.len() <= 1
        && whole
        && from
        && !early
        && !step.many
}

fn git_loses(step: &Step) -> bool {
    let words = &step.cmd.words;
    let mut sub = 1;
    while let Some(word) = words.get(sub).filter(|word| word.starts_with('-')) {
        sub += 1 + usize::from(GIT_VALUED.contains(&word.as_str()));
    }
    let Some(name) = words.get(sub) else {
        return step.many;
    };
    let name = name.to_ascii_lowercase();
    let only_shows = name == "stash"
        && !step.many
        && step.cmd.filled.get(sub + 1) != Some(&true)
        && matches!(
            words.get(sub + 1).map(String::as_str),
            Some("list" | "show")
        );
    GIT_LOSES.contains(&name.as_str()) && !only_shows && !makes_a_branch(step, sub)
}

fn sized(args: &[String]) -> Vec<&String> {
    let mut found = Vec::new();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        if SIZE_VALUED.contains(&word.as_str()) {
            words.next();
        } else if !word.starts_with('-') {
            found.push(word);
        }
    }
    found
}

impl Work<'_> {
    fn spare(&self, step: &Step, target: &str) -> bool {
        let dir = step.dir.as_deref();
        let made = |path: PathBuf| {
            let named = forms(None, &path.to_string_lossy());
            let mut made = self.made.iter();
            !exists(&path) && made.any(|own| named.iter().any(|named| covers(own, named)))
        };
        temporary(self.place, target)
            || self.place.removable(dir, target, self.confined)
            || at(dir, target).is_some_and(made)
    }

    fn moves_over(&self, step: &Step) -> bool {
        let Some(own) = moves(step) else {
            return true;
        };
        own.iter().any(|own| {
            let to = own.to.to_string_lossy();
            let same = |path: &Path| path.to_string_lossy().eq_ignore_ascii_case(&to);
            let twice = |other: &Moved| other.from != own.from && same(&other.to);
            exists(&own.to) && !self.place.removable(None, &to, self.confined)
                || self.moved.iter().any(twice)
        })
    }

    fn loses(&self, step: &Step) -> bool {
        let Some((head, args)) = step.cmd.words.split_first() else {
            return false;
        };
        let name = name_of(head);
        let spare = |targets: Vec<&String>| {
            !step.many && targets.iter().all(|target| self.spare(step, target))
        };
        match name.as_str() {
            "git" => git_loses(step),
            "mv" => self.moves_over(step),
            "truncate" => !spare(sized(args)),
            name => REMOVERS.contains(&name) && !spare(operands(args)),
        }
    }
}
