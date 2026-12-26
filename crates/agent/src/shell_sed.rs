use regex::Regex;
use std::sync::OnceLock;

pub(crate) fn sed_writes(args: &[String]) -> Vec<String> {
    static WRITES: OnceLock<Option<Regex>> = OnceLock::new();
    let (mut scripts, mut files) = (Vec::new(), Vec::new());
    let (mut in_place, mut named) = (false, false);
    let mut words = args.iter();
    while let Some(arg) = words.next() {
        let short = arg.strip_prefix('-').filter(|rest| !rest.starts_with('-'));
        let flag = short.and_then(|rest| rest.find(['i', 'e', 'f']).map(|at| rest.split_at(at)));
        match flag {
            Some((_, rest)) if rest.starts_with('i') => in_place = true,
            Some((_, rest)) => {
                named = true;
                let given = match &rest[1..] {
                    "" => words.next().map(String::as_str).unwrap_or(""),
                    attached => attached,
                };
                if rest.starts_with('e') {
                    scripts.push(given.to_string());
                }
            }
            None if arg.starts_with("--in-place") => in_place = true,
            None if arg == "--expression" || arg == "--file" => {
                named = true;
                scripts.extend(words.next().cloned());
            }
            None if arg.starts_with("--expression=") => {
                named = true;
                scripts.push(arg["--expression=".len()..].to_string());
            }
            None if arg.starts_with('-') => named |= arg.starts_with("--file="),
            None if arg.is_empty() => {}
            None if !named && scripts.is_empty() => {
                named = true;
                scripts.push(arg.clone());
            }
            None => files.push(arg.clone()),
        }
    }
    if !in_place {
        files.clear();
    }
    let writes = WRITES.get_or_init(|| Regex::new(r"(?m)w[ \t]+([^\s;}]+)").ok());
    if let Some(writes) = writes {
        for script in &scripts {
            files.extend(writes.captures_iter(script).map(|to| to[1].to_string()));
        }
    }
    files
}

fn plain_script(script: &str) -> bool {
    static PLAIN: OnceLock<Option<Regex>> = OnceLock::new();
    let plain = PLAIN.get_or_init(|| {
        let found = |own: &str| {
            let item = format!(r"\[:[a-z]+:\]|\\?[^\[\]\\{own}\n]");
            let first = format!(r"\]|\[:[a-z]+:\]|[^\[\]\\^{own}\n]|\\[^\[\]\\{own}\n]");
            let set = format!(r"\[\^?(?:{first})(?:{item})*\]");
            format!(r"(?:{set}|[^\[{own}\\\n]|\\[^\n])*")
        };
        let at = format!(r"(?:\d+|\$|/{}/)", found("/"));
        let swap = [("/", "/"), (r"\|", "|"), ("#", "#")]
            .map(|(mark, own)| {
                let made = format!(r"(?:[^{own}\\\n]|\\[^\n])*");
                format!("{mark}{}{mark}{made}{mark}", found(own))
            })
            .join("|");
        let act = format!("(?:[pdq=]|s(?:{swap})[gpiI0-9]*)");
        Regex::new(&format!(
            r"^[ ;]*(?:(?:{at}(?: *, *{at})?)?[ !]*{act}(?: *;[ ;]*| *$))+$"
        ))
        .ok()
    });
    plain.as_ref().is_some_and(|re| re.is_match(script))
}

pub(crate) fn sed_files(args: &[String]) -> Option<Vec<usize>> {
    let (mut scripts, mut files) = (Vec::new(), Vec::new());
    let mut named = false;
    let mut words = args.iter().enumerate().peekable();
    while let Some((at, arg)) = words.next() {
        let flags = arg.strip_prefix('-').filter(|rest| !rest.is_empty());
        match arg.as_str() {
            "-i" => {
                words.next_if(|(_, suffix)| suffix.is_empty());
            }
            "-e" | "--expression" => {
                scripts.push(words.next()?.1);
                named = true;
            }
            "--quiet" | "--silent" => {}
            _ if arg.starts_with("-i") || arg.starts_with("--in-place") => {}
            _ if flags.is_some_and(|rest| rest.chars().all(|c| "nErs".contains(c))) => {}
            _ if flags.is_some() => return None,
            _ if !named => {
                scripts.push(arg);
                named = true;
            }
            _ => files.push(at),
        }
    }
    let plain = scripts.iter().all(|script| plain_script(script));
    plain.then_some(files)
}

pub(crate) fn sed_reads(args: &[String]) -> bool {
    let (flags, words): (Vec<&String>, Vec<&String>) =
        args.iter().partition(|arg| arg.starts_with('-'));
    static PRINTS: OnceLock<Option<Regex>> = OnceLock::new();
    let prints = PRINTS.get_or_init(|| {
        let at = r"(?:\d+|\$|/(?:[^/\\\n]|\\[^\n])+/)";
        Regex::new(&format!(r"^[ ;]*(?:(?:{at}(?: *, *{at})?)? *p[ ;]*)+$")).ok()
    });
    let shows = |script: &&String| prints.as_ref().is_some_and(|re| re.is_match(script));
    !flags.is_empty() && flags.iter().all(|flag| *flag == "-n") && words.first().is_some_and(shows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bracket_that_holds_the_mark_is_not_plain() {
        for script in [
            "s/[/x/;s/y/]/;/w src/p",
            "s/[/]/x/",
            "s/[^/]*$/x/",
            "s/[\\/]/x/",
            "s|[|]|x|",
            "s#[^#]#x#",
            "/[/p;/]/p",
            "s/[]/x/]/y/",
            "s/[^]/x/]/y/",
            "s/[a\\]/x/]/y/",
            "s/[[]/x/",
            "s/[a/x/",
            "s/a/b/w src",
        ] {
            assert!(!plain_script(script), "{script}");
        }
        for script in [
            "s/[a-z.]*/x/g",
            "s/[^<>]*>/[/",
            "s|[^/]*/||",
            "s/[[:space:]]*$//",
            "s/[]a]/x/",
            "s/[^]a]/x/",
            "s/\\[a\\]/x/",
            "s/[\\t ]/x/",
            "/[0-9]/p",
            "/^[a-z]/,/[.]$/d",
        ] {
            assert!(plain_script(script), "{script}");
        }
    }
}
