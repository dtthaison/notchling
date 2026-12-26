use crate::auto_shell::{name_of, SCRIPTS, SHELLS};
use crate::shell_confined::code_in;
use crate::shell_loose::{spread_by_xargs, Step, WRITES};
use crate::shell_paths::{placed, GLOBS};
use crate::shell_programs::{program, Program};
use crate::shell_reader::Input;

const AWKS: &[&str] = &["awk", "gawk", "mawk", "nawk"];
const PRINTS: &[&str] = &["echo", "printf"];
const QUIET: &[&str] = &["cd", "mkdir", "chmod", "true", ":"];
const SLOTS: &[&str] = &["{}", "%", "@"];
const PYTHON_SWITCHES: &str = "bBdEiIOPqsSuvx";

fn unseen(step: &Step, at: usize) -> bool {
    let word = step.cmd.words.get(at);
    step.cmd.filled.get(at) == Some(&true) && word.is_some_and(|word| word.contains('$'))
}

pub(crate) fn unseen_args(step: &Step) -> bool {
    let cmd = &step.cmd;
    let named_by_files = |at: usize| {
        cmd.glob.get(at) == Some(&true)
            || cmd.filled.get(at) == Some(&true) && cmd.words[at].contains(GLOBS)
    };
    step.many || (1..cmd.words.len()).any(|at| unseen(step, at) || named_by_files(at))
}

pub(crate) fn named_by_input(step: &Step) -> bool {
    let slot = |word: &String| word.contains("{}") || SLOTS.contains(&word.as_str());
    let count = |word: &String| word.parse::<u32>().is_ok();
    let mut after = step.before.iter().rev();
    let mut after = after.by_ref().take_while(|word| name_of(word) != "xargs");
    step.many
        && match step.cmd.words.first() {
            Some(head) => slot(head),
            None => {
                spread_by_xargs(&step.before)
                    && after.any(|word| !word.starts_with('-') && !slot(word) && !count(word))
            }
        }
}

fn awk_program(args: &[String]) -> usize {
    let mut at = 0;
    while let Some(arg) = args.get(at).filter(|arg| arg.starts_with('-')) {
        at += 1 + usize::from(matches!(arg.as_str(), "-F" | "-v" | "-f"));
    }
    at + 1
}

fn python_code(name: &str, args: &[String]) -> Option<usize> {
    let gives = |arg: &String| {
        let letters = arg.strip_prefix('-').and_then(|arg| arg.strip_suffix('c'));
        letters.is_some_and(|letters| letters.chars().all(|c| PYTHON_SWITCHES.contains(c)))
    };
    let at = args.iter().position(gives)?;
    name.starts_with("python").then_some(at + 2)
}

fn code_words(name: &str, args: &[String]) -> usize {
    if AWKS.contains(&name) {
        return awk_program(args);
    }
    if !SCRIPTS.contains(&name) && !SHELLS.contains(&name) {
        return 0;
    }
    match program(name, args) {
        Program::File(at) => at + 1,
        Program::Text => python_code(name, args).unwrap_or(args.len()),
        Program::Module(_) | Program::Input => args.len(),
        Program::Nothing => 0,
    }
}

pub(crate) fn hides_code(step: &Step) -> bool {
    let Some((head, args)) = step.cmd.words.split_first() else {
        return step.hidden || step.many;
    };
    let name = name_of(head);
    let words = code_words(&name, args);
    let fed = words > 0 && program(&name, args) == Program::Input;
    let known = [AWKS, SCRIPTS, SHELLS];
    let slot = || {
        step.cmd
            .words
            .iter()
            .take(words + 1)
            .any(|word| word.contains("{}"))
    };
    let spread = step.many && (spread_by_xargs(&step.before) || slot());
    step.hidden
        || spread && known.iter().any(|names| names.contains(&name.as_str()))
        || (0..=words).any(|at| unseen(step, at))
        || fed && step.input.as_ref().is_some_and(Input::hidden)
}

fn printed(step: &Step) -> Option<String> {
    let (head, args) = step.cmd.words.split_first()?;
    if PRINTS.contains(&head.as_str()) {
        return (!step.cmd.glob.contains(&true)).then(|| args.join(" "));
    }
    let input = step.input.as_ref().filter(|input| !input.hidden())?;
    let copies = head == "cat" && args.iter().all(|arg| arg == "-");
    input.body.clone().filter(|_| copies)
}

pub(crate) fn made_in_sight(steps: &[Step]) -> Option<String> {
    let mut text = String::new();
    let (mut open, mut ran) = (false, false);
    for step in steps {
        let words = &step.cmd.words;
        if step.many || step.hidden || (0..words.len()).any(|at| unseen(step, at)) {
            return None;
        }
        let head = words.first().map(String::as_str).unwrap_or("");
        if head == WRITES {
            if ran {
                return None;
            }
            open = true;
            continue;
        }
        if open || PRINTS.contains(&head) {
            text.push_str(&printed(step)?);
            text.push('\n');
            open = false;
            continue;
        }
        let mut runs = Vec::new();
        placed(&step.cmd, step.dir.as_deref(), &mut runs);
        let code = !runs.is_empty() || code_in(step);
        if !code && !head.is_empty() && !QUIET.contains(&head) {
            return None;
        }
        ran |= code;
    }
    (!open).then_some(text)
}
