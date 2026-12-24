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
