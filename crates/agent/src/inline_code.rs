use crate::auto_hard_ask::SECRET_READ;
use crate::auto_shell::{DELETES, NOT_PLAIN};
use crate::shell_confined::Place;
use crate::shell_paths::secret_path;
use regex::Regex;
use std::path::Path;
use std::sync::OnceLock;

const MAX_CODE_TEXTS: usize = 4000;
const LITERAL_MAX: usize = 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum At {
    Open,
    Quote,
    Escaped,
    Inside(char),
}

fn scan(text: &str) -> (Vec<(usize, char, At)>, bool) {
    let mut out = Vec::with_capacity(text.len());
    let mut quote: Option<char> = None;
    let mut chars = text.char_indices();
    while let Some((i, c)) = chars.next() {
        if quote == Some(c) {
            quote = None;
            out.push((i, c, At::Quote));
        } else if c == '\\' && quote != Some('\'') {
            out.push((i, c, At::Escaped));
            if let Some((j, next)) = chars.next() {
                out.push((j, next, At::Escaped));
            }
        } else if let Some(q) = quote {
            out.push((i, c, At::Inside(q)));
        } else if matches!(c, '\'' | '"') {
            quote = Some(c);
            out.push((i, c, At::Quote));
        } else {
            out.push((i, c, At::Open));
        }
    }
    (out, quote.is_none())
}

pub(crate) fn quiet_redirect(text: &str) -> Option<usize> {
    static QUIET: OnceLock<Option<Regex>> = OnceLock::new();
    let re = QUIET
        .get_or_init(|| {
            Regex::new(
                r"^((?:[12]?>{1,2}[ \t]?/dev/null|[12]?>&[12]|<[ \t]?/dev/null))(?:$|[ \t\n;|])",
            )
            .ok()
        })
        .as_ref()?;
    re.captures(text)?.get(1).map(|found| found.end())
}

pub(crate) fn without_quiet_redirects(command: &str) -> String {
    if !command.contains(['>', '<']) {
        return command.to_string();
    }
    let (chars, _) = scan(command);
    let mut out = String::with_capacity(command.len());
    let (mut skip_to, mut fresh) = (0, true);
    for (i, c, at) in chars {
        if i < skip_to {
            continue;
        }
        if at == At::Open && fresh {
            if let Some(len) = quiet_redirect(&command[i..]) {
                out.push(' ');
                skip_to = i + len;
                continue;
            }
        }
        fresh = at == At::Open && matches!(c, ' ' | '\t' | '\n' | ';' | '|');
        out.push(c);
    }
    out
}

fn without_slash_marks(code: &str) -> String {
    static MARKS: OnceLock<Option<Regex>> = OnceLock::new();
    static ROOTED: OnceLock<Option<Regex>> = OnceLock::new();
    let marks = MARKS.get_or_init(|| {
        Regex::new(
            r#"(\.\s*(?:r?split|[lr]?strip|replace|count|r?find|index|startswith|endswith|startsWith|endsWith|indexOf|includes)\s*\(\s*)(?:'/'|"/")|(?:'/'|"/")(\.join\b| in\b)"#,
        )
        .ok()
    });
    let rooted =
        ROOTED.get_or_init(|| Regex::new(r#"\[\s*(?:''|"")\s*[,\]]|[(,]\s*(?:''|"")\s*,"#).ok());
    match (marks, rooted) {
        (Some(marks), Some(rooted)) if !rooted.is_match(code) => {
            marks.replace_all(code, "${1}''${2}").into_owned()
        }
        _ => code.to_string(),
    }
}

fn without_id_names(dir: &Path, code: &str) -> String {
    static COLUMNS: OnceLock<Option<Regex>> = OnceLock::new();
    static NAMES: OnceLock<Option<Regex>> = OnceLock::new();
    static JOINED: OnceLock<Option<Regex>> = OnceLock::new();
    const FILES: &[&str] = &["rsa", "dsa", "ecdsa", "ed25519", "xmss"];
    let columns = COLUMNS.get_or_init(|| {
        Regex::new(
            r#"(?:^|[^*\s])\s*\[\s*(?:'\w+'|"\w+")(?:\s*,\s*(?:'\w+'|"\w+"))*\s*\]|\.\s*(?:get|groupby|sort_values|set_index)\(\s*(?:'\w+'|"\w+")|[{,]\s*(?:'\w+'|"\w+")\s*:"#,
        )
        .ok()
    });
    let names = NAMES.get_or_init(|| Regex::new(r#"'(id_\w+)'|"(id_\w+)""#).ok());
    let joined = JOINED.get_or_init(|| {
        Regex::new(
            r#"\bpath\s*\.\s*join\b|\bjoinpath\b|\bimport\b[^\n]*\bjoin\b|\bPath\s*\([^)\n]*[,*]|/['"]\s*\+|[/+]\s*[\[(]+\s*['"]|/\s*['"]|\*\s*[\[{]|\*\(\s*\["#,
        )
        .ok()
    });
    let (Some(columns), Some(names), Some(joined)) = (columns, names, joined) else {
        return code.to_string();
    };
    let slash_join = ["'/'.join", "\"/\".join"]
        .iter()
        .any(|join| code.contains(join));
    if slash_join || joined.is_match(&without_slash_marks(code)) {
        return code.to_string();
    }
    let without = |found: &regex::Captures| {
        let name = found.get(1).or_else(|| found.get(2));
        let name = name.map_or("", |name| name.as_str());
        let lower = name.to_lowercase();
        let key = FILES.iter().any(|file| lower[3..].starts_with(file));
        if key || dir.join(name).symlink_metadata().is_ok() {
            found[0].to_string()
        } else {
            "'x'".to_string()
        }
    };
    columns
        .replace_all(code, |found: &regex::Captures| {
            names.replace_all(&found[0], without).into_owned()
        })
        .into_owned()
}

pub(crate) fn code_ask(dir: Option<&Path>, code: &str, place: &Place) -> Option<&'static str> {
    static DELETES_ALL: OnceLock<Option<Regex>> = OnceLock::new();
    let deletes = DELETES_ALL
        .get_or_init(|| {
            Regex::new(
                r"\b(rmtree|removedirs|rm_rf|rm_r|rmSync|rmdirSync|rimraf|emptyDir(?:Sync)?|remove_dir_all)\b|\brm\s+-[a-zA-Z]*[rR]",
            )
            .ok()
        })
        .as_ref()
        .is_none_or(|re| re.is_match(code));
    if deletes {
        return Some(DELETES);
    }
    let here = dir.unwrap_or(Path::new(""));
    let shown = without_slash_marks(&without_id_names(here, code));
    let texts = literals(&shown);
    if texts.len() > MAX_CODE_TEXTS {
        return Some(NOT_PLAIN);
    }
    texts
        .into_iter()
        .filter(|text| text.len() <= LITERAL_MAX && !matches!(*text, "/" | "~" | "." | ".."))
        .find_map(|text| {
            if secret_path(dir, text) {
                Some(SECRET_READ)
            } else {
                place.path_ask(dir, text)
            }
        })
}

fn literals(code: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for line in code.split(['\n', '\r']) {
        for quote in ['"', '\'', '`'] {
            let marks: Vec<usize> = line.match_indices(quote).map(|(i, _)| i).collect();
            out.extend(marks.windows(2).map(|w| &line[w[0] + 1..w[1]]));
            if let Some(last) = marks.last() {
                out.push(&line[last + 1..]);
            }
        }
    }
    out.extend(
        code.lines()
            .map(str::trim)
            .filter(|line| line.starts_with(['/', '~']) && !line.starts_with("//"))
            .filter(|line| !line.starts_with("/*")),
    );
    out.retain(|text| !text.is_empty());
    out
}

#[cfg(all(test, unix))]
#[path = "inline_code_tests.rs"]
mod tests;
