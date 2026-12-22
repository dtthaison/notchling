use crate::auto_hard_ask::path_ask;
use crate::shell_paths::secret_path;
use crate::tools::paths;
use regex::Regex;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const INPUT: &str = "notchling-inline-input";
const BIN_FOLDERS: &[&str] = &["/usr/bin/", "/usr/local/bin/", "/opt/homebrew/bin/"];
const PYTHON_FLAGS: &[&str] = &["-u", "-I", "-B", "-s", "-E"];
const CHANGES_SHELL: &[&str] = &[
    "export",
    "declare",
    "typeset",
    "local",
    "readonly",
    "alias",
    "unalias",
    "unset",
    "set",
    "shopt",
    "setopt",
    "source",
    ".",
    "function",
    "trap",
    "hash",
    "enable",
    "pushd",
    "popd",
    "read",
    "mapfile",
    "readarray",
    "getopts",
    "let",
    "eval",
    "exec",
    "builtin",
    "command",
    "wait",
];
const WRAPPERS: &[&str] = &[
    "env",
    "arch",
    "nice",
    "nohup",
    "xargs",
    "find",
    "sudo",
    "caffeinate",
    "stdbuf",
    "timeout",
];
const STARTS_A_BLOCK: &[&str] = &[
    "nocorrect",
    "noglob",
    "repeat",
    "foreach",
    "-",
    "if",
    "then",
    "elif",
    "else",
    "fi",
    "for",
    "while",
    "until",
    "do",
    "done",
    "case",
    "esac",
    "select",
    "time",
    "coproc",
    "in",
];
const PLACES_FILES: &[&str] = &[
    "gzip", "bzip2", "bunzip2", "xz", "unxz", "7z", "cp", "mv", "ln", "tar", "unzip", "gunzip",
    "rsync", "install", "ditto", "tee", "curl", "wget", "scp", "sftp", "cpio", "patch", "dd",
    "make", "git",
];
const READS_GIT: &[&str] = &[
    "status",
    "diff",
    "log",
    "show",
    "ls-files",
    "rev-parse",
    "grep",
    "blame",
    "branch",
];
const MAX_FOLDERS: usize = 16;
const MAX_LITERALS: usize = 400;
const LITERAL_MAX: usize = 1024;
const SAFE_DUNDERS: &[&str] = &[
    "__name__",
    "__main__",
    "__file__",
    "__doc__",
    "__version__",
    "__future__",
    "__all__",
    "__init__",
    "__post_init__",
    "__repr__",
    "__str__",
    "__len__",
    "__iter__",
    "__next__",
    "__enter__",
    "__exit__",
    "__eq__",
    "__lt__",
    "__hash__",
    "__contains__",
    "__getitem__",
];

const ANY_CODE: &[&str] = &[
    r"\bnotchlingd\.(sock|lock)|Application Support/Notchling|\.sock\b",
    r"\\(x[2-7]|u00[2-7]|u\{0*[2-7][0-9a-fA-F]\}|U000000[2-7]|N\{|0?[4-7][0-7]|1[0-7]{2})",
    r"\b(eval|exec|execfile)\b",
    r"\b(WebSocket|XMLHttpRequest|EventSource)\b",
];

const PYTHON_CODE: &[&str] = &[
    r"\b(subprocess|popen\w*|posix\w*|pty|ctypes|cffi|socket\w*|ssl)\b",
    r"(?i)\bpopen\w*",
    r"\b(urllib\w*|httplib\w*|httpx|aiohttp|ftplib|smtplib|imaplib|poplib|telnetlib|nntplib|xmlrpc|paramiko|fabric|webbrowser|antigravity)\b",
    r"\b(importlib|imp|runpy|pkgutil|zipimport|builtins|marshal|c?[pP]ickle|shelve|dill|joblib|multiprocessing|concurrent|asyncio|signal|code|codeop|timeit|cProfile|profile|pdb|bdb|doctest|trace|venv|ensurepip|pip|sh|pexpect|psutil|http|requests|unittest|pytest|nose|git|dulwich|plumbum|invoke)\s*\.",
    r"\b(import|from)\b[^\n]*\b(importlib|imp|runpy|pkgutil|zipimport|builtins|marshal|c?[pP]ickle|shelve|dill|joblib|multiprocessing|concurrent|asyncio|signal|code|codeop|timeit|cProfile|profile|pdb|bdb|doctest|trace|venv|ensurepip|pip|sh|pexpect|psutil|http|requests|unittest|pytest|nose|git|dulwich|plumbum|invoke)\b",
    r"\bimport\b[^\n]*\b(os|sys|shutil|pathlib)\s+as\b",
    r"\bfrom\s+(os|sys|shutil)\s+import\b",
    r"\bos\s*\.\s*(system|exec\w*|spawn\w*|startfile|fork\w*|kill\w*|remove\w*|unlink|rmdir|truncate|chmod|lchmod|chown|lchown|chflags|symlink|link|mkfifo|mknod|chroot|environ\w*|getenv\w*|putenv|unsetenv|open|dup2?)\b",
    r"[(\[=:]\s*(os|sys|shutil)\s*([,;)\]}]|$)",
    r"\b(os|sys|shutil)\s*[)\]}\[]",
    r"\bsys\s*\.\s*(modules|path\w*|meta_path|settrace|setprofile)\b",
    r"\b(rmtree|unlink|rmdir|removedirs|send2trash|symlink_to|hardlink_to|expanduser|expandvars|f?chdir|pardir)\b",
    r"\.\s*home\s*\(",
    r"\.\s*sep\b",
    r"\bos\s*\.\s*path\s+import\b(\s*[(*]|[^\n;]*\b(split|sep)\b)",
    r"\b(getattr|setattr|delattr|globals|locals|vars|breakpoint|attrgetter|methodcaller)\b",
    r"(^|[^.\w])compile\s*\(",
    r"\bcoding[:=]",
];

const NODE_CODE: &[&str] = &[
    r"\b(child_process|worker_threads|cluster|dgram|inspector|repl|createRequire|WebAssembly|Reflect|globalThis|global|Function|chdir)\b",
    r#"\.\s*constructor\b|\[\s*['"`]constructor|\bconstructor['"`]?\s*[:=,}\]]"#,
    r#"['"`](node:)?(net|tls|http|https|http2|dns|vm|module|process|v8|wasi|axios|got|undici|execa|shelljs|zx|ws|node-fetch|puppeteer|playwright|mocha|jest|vitest|rimraf|del|simple-git|fs-extra|graceful-fs|trash)(/[^'"`]*)?['"`]"#,
    r"\bfetch\b",
    r"\bprocess\s*(\[|[;,)\]}]|\?\.\s*\[|\??\.\s*(env|kill|binding|dlopen|_\w+|mainModule|getBuiltinModule|setuid|setgid)\b)",
    r"=\s*process\s*$",
    r"\b(unlink\w*|rmdir\w*|rm|rmSync|truncate\w*|ftruncate\w*|symlink\w*|linkSync|removeSync|emptyDir\w*|chmod\w*|chown\w*|lchown\w*|homedir)\b",
    r#"\b(require|import)\s*\(\s*([^'"\s]|['"][./])"#,
    r#"\brequire\s*([^(\s]|$)"#,
    r"\.\s*link\s*\(",
    r#"\b(from|import)\s*['"][./]"#,
    r"\[\s*['`\x22]\w*['`\x22]\s*\+",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lang {
    Python,
    Node,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum At {
    Open,
    Quote,
    Escaped,
    Inside(char),
}

struct Word {
    from: usize,
    to: usize,
    text: String,
    quote: Option<char>,
    bare: bool,
}

pub(crate) struct Reach<'a> {
    pub folder: &'a Path,
    pub temp: Option<&'a Path>,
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

fn quiet_redirect(text: &str) -> Option<usize> {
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

struct Heredoc {
    rest: String,
    body: String,
}

fn take_heredoc(command: &str) -> Option<Option<Heredoc>> {
    static OPENS: OnceLock<Option<Regex>> = OnceLock::new();
    let (chars, _) = scan(command);
    let Some(start) = chars.windows(2).find_map(|w| {
        (w[0].1 == '<' && w[1].1 == '<' && w[0].2 == At::Open && w[1].2 == At::Open)
            .then_some(w[0].0)
    }) else {
        return Some(None);
    };
    let opens = OPENS
        .get_or_init(|| {
            Regex::new(r#"^<<[ \t]?(?:'([A-Za-z_][A-Za-z0-9_]*)'|"([A-Za-z_][A-Za-z0-9_]*)")"#).ok()
        })
        .as_ref()?;
    let found = opens.captures(&command[start..])?;
    let name = found.get(1).or_else(|| found.get(2))?.as_str();
    let after = &command[start + found.get(0)?.end()..];
    if !after.starts_with([' ', '\t', '\n', ';', '|']) {
        return None;
    }
    let (tail, lines) = after.split_once('\n')?;
    let (marks, closed) = scan(tail);
    if !closed || marks.iter().any(|(_, _, at)| *at == At::Escaped) {
        return None;
    }
    let mut end = 0;
    for line in lines.split_inclusive('\n') {
        if line.strip_suffix('\n').unwrap_or(line) == name {
            return Some(Some(Heredoc {
                rest: format!(
                    "{} {INPUT} {tail}\n{}",
                    &command[..start],
                    &lines[end + line.len()..]
                ),
                body: lines[..end].to_string(),
            }));
        }
        end += line.len();
    }
    None
}

fn commands(text: &str) -> Option<Vec<Vec<Word>>> {
    let (chars, closed) = scan(text);
    if !closed {
        return None;
    }
    let mut commands = vec![Vec::new()];
    let mut word: Option<Word> = None;
    let mut chars = chars.into_iter().peekable();
    while let Some((i, c, at)) = chars.next() {
        let breaks = at == At::Open && matches!(c, ' ' | '\t' | '\n' | ';' | '|' | '&');
        if breaks {
            if let Some(done) = word.take() {
                commands.last_mut()?.push(done);
            }
            if c == '&'
                && !chars
                    .next()
                    .is_some_and(|(_, c, at)| c == '&' && at == At::Open)
            {
                return None;
            }
            if !matches!(c, ' ' | '\t') {
                commands.push(Vec::new());
            }
            continue;
        }
        if at == At::Open && matches!(c, '`' | '(' | ')' | '{' | '}' | '<' | '>' | '#' | '!') {
            return None;
        }
        let current = word.get_or_insert_with(|| Word {
            from: i,
            to: i,
            text: String::new(),
            quote: (at == At::Quote).then_some(c),
            bare: at == At::Open,
        });
        current.bare &= at == At::Open;
        let closes = at == At::Quote && current.to > current.from;
        if closes {
            let ends = chars.peek().is_none_or(|(_, next, at)| {
                *at == At::Open && matches!(next, ' ' | '\t' | '\n' | ';' | '|' | '&')
            });
            if !ends {
                current.quote = None;
            }
        }
        if at != At::Quote {
            current.text.push(c);
        }
        current.to = i + c.len_utf8();
    }
    if let Some(done) = word {
        commands.last_mut()?.push(done);
    }
    commands.retain(|words| !words.is_empty());
    Some(commands)
}

fn lang_of(word: &Word) -> Option<Lang> {
    static NAMES: OnceLock<Option<Regex>> = OnceLock::new();
    if !word.bare {
        return None;
    }
    let name = BIN_FOLDERS
        .iter()
        .find_map(|folder| word.text.strip_prefix(folder))
        .unwrap_or(&word.text);
    if name == "node" {
        return Some(Lang::Node);
    }
    NAMES
        .get_or_init(|| Regex::new(r"^python(3(\.\d{1,2})?)?$").ok())
        .as_ref()?
        .is_match(name)
        .then_some(Lang::Python)
}

fn literal(word: &Word) -> Option<String> {
    let quote = word.quote?;
    if quote == '\'' {
        return Some(word.text.clone());
    }
    let mut out = String::with_capacity(word.text.len());
    let mut chars = word.text.chars();
    while let Some(c) = chars.next() {
        match c {
            '$' | '`' => return None,
            '\\' => match chars.next()? {
                next @ ('"' | '\\') => out.push(next),
                '\n' | '$' | '`' => return None,
                next => out.extend(['\\', next]),
            },
            _ => out.push(c),
        }
    }
    Some(out)
}

struct Piece {
    lang: Lang,
    code: String,
    from: usize,
    to: usize,
}

fn piece(words: &[Word], body: Option<&str>) -> Option<Option<Piece>> {
    let has_input = words.iter().any(|w| w.text.contains(INPUT));
    let Some(lang) = lang_of(words.first()?) else {
        return if has_input { None } else { Some(None) };
    };
    let flag = if lang == Lang::Python { "-c" } else { "-e" };
    let mut at = 1;
    while words
        .get(at)
        .is_some_and(|w| w.bare && lang == Lang::Python && PYTHON_FLAGS.contains(&&w.text[..]))
    {
        at += 1;
    }
    let from = words[0].from;
    let next = words.get(at)?;
    if next.bare && next.text == flag && !has_input {
        let code = words.get(at + 1)?;
        return Some(Some(Piece {
            lang,
            code: literal(code)?,
            from,
            to: code.to,
        }));
    }
    if !has_input {
        return Some(None);
    }
    let last = if next.bare && next.text == "-" {
        words.get(at + 1)?
    } else {
        next
    };
    (last.bare && last.text == INPUT).then_some(())?;
    Some(Some(Piece {
        lang,
        code: body?.to_string(),
        from,
        to: last.to,
    }))
}

fn compiled(list: &[&str]) -> Vec<Option<Regex>> {
    list.iter()
        .map(|pattern| Regex::new(&format!("(?m){pattern}")).ok())
        .collect()
}

fn reaches_out(lang: Lang, code: &str) -> bool {
    static ANY: OnceLock<Vec<Option<Regex>>> = OnceLock::new();
    static PYTHON: OnceLock<Vec<Option<Regex>>> = OnceLock::new();
    static NODE: OnceLock<Vec<Option<Regex>>> = OnceLock::new();
    static DUNDERS: OnceLock<Option<Regex>> = OnceLock::new();
    let own = match lang {
        Lang::Python => PYTHON.get_or_init(|| compiled(PYTHON_CODE)),
        Lang::Node => NODE.get_or_init(|| compiled(NODE_CODE)),
    };
    let named = ANY
        .get_or_init(|| compiled(ANY_CODE))
        .iter()
        .chain(own)
        .any(|re| re.as_ref().is_none_or(|re| re.is_match(code)));
    let dunder = DUNDERS
        .get_or_init(|| Regex::new(r"__\w+").ok())
        .as_ref()
        .is_none_or(|re| {
            re.find_iter(code)
                .any(|found| !SAFE_DUNDERS.contains(&found.as_str()))
        });
    named || dunder
}

fn looks_like_ascii(c: char) -> bool {
    let turns = matches!(c as u32, 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069);
    let same_line = matches!(c as u32, 0xFE33 | 0xFE34 | 0xFE4D..=0xFE4F | 0xFF3F);
    let same_letter = matches!(c as u32,
        0xAA | 0xBA | 0x132..=0x133 | 0x13F..=0x140 | 0x149 | 0x17F | 0x1C4..=0x1CC
        | 0x1F1..=0x1F3 | 0x2B0..=0x2B8 | 0x2E0..=0x2E4 | 0x1D2C..=0x1DBF | 0x1E9A
        | 0x2071 | 0x207F | 0x2090..=0x209C | 0x2102..=0x2149 | 0x2160..=0x217F
        | 0x2C7C..=0x2C7D | 0xFB00..=0xFB06 | 0xFF10..=0xFF5A | 0x10780..=0x107BF
        | 0x1D400..=0x1D7FF);
    let new_letter = matches!(c as u32, 0xA7F1..=0xA7F4 | 0x1CCD6..=0x1CCF9 | 0x1FBF0..=0x1FBF9);
    turns || same_line || new_letter || same_letter && c.is_alphanumeric()
}

fn climbs_from_here(code: &str) -> bool {
    static HERE: OnceLock<Option<Regex>> = OnceLock::new();
    static UP: OnceLock<Option<Regex>> = OnceLock::new();
    let found = |cell: &'static OnceLock<Option<Regex>>, pattern: &str| {
        cell.get_or_init(|| Regex::new(pattern).ok())
            .as_ref()
            .is_none_or(|re| re.is_match(code))
    };
    found(
        &HERE,
        r"\b(cwd|getcwdb?|absolute|resolve|abspath|realpath)\b",
    ) && found(
        &UP,
        r"\b(parents?|dirname)\b|\bpath\s*\.\s*split\b|\b(?:get)?cwdb?\s*\(\s*\)\s*\.\s*r?split\b",
    )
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

fn comment_mark(text: &str) -> bool {
    let rest = text.trim_start_matches(['/', '*']);
    rest.len() < text.len()
        && rest.starts_with([' ', '\t'])
        && rest.trim_start().starts_with(|c: char| c != '/')
}

fn starts_like_a_path(text: &str) -> bool {
    !comment_mark(text)
        && text.strip_prefix('/').is_some_and(|rest| {
            !rest.starts_with(|c: char| c.is_whitespace() || ">),;:+\"'".contains(c))
        })
}

fn readings(code: &str) -> Vec<String> {
    let code = code
        .replace("split(os.sep)", "split()")
        .replace("split(os.path.sep)", "split()");
    if !code.contains("\\\n") {
        return vec![code];
    }
    let (tight, spaced) = (code.replace("\\\n", ""), code.replace("\\\n", " "));
    vec![code, tight, spaced]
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

impl Reach<'_> {
    fn roots(&self) -> Vec<PathBuf> {
        let mut roots = vec![PathBuf::from("/tmp"), PathBuf::from("/private/tmp")];
        for root in std::iter::once(self.folder).chain(self.temp) {
            roots.push(root.to_path_buf());
            roots.extend(root.canonicalize().ok());
        }
        roots
    }

    fn inside(&self, dir: &Path, given: &str) -> bool {
        let path = paths::lexical(&dir.join(given));
        let roots = self.roots();
        let within = |path: &Path| roots.iter().any(|root| path.starts_with(root));
        within(&path) && paths::real(&path).is_ok_and(|real| within(&real))
    }

    fn text_ok(&self, dir: &Path, text: &str) -> bool {
        if text.len() > LITERAL_MAX {
            return !text.starts_with(['/', '~']);
        }
        let exists = dir.join(text).symlink_metadata().is_ok();
        let climbs = text.split('/').any(|part| part == "..");
        if text.starts_with('~') || secret_path(Some(dir), text) {
            return false;
        }
        if (starts_like_a_path(text) || climbs || exists) && !self.inside(dir, text) {
            return false;
        }
        let path = paths::lexical(&dir.join(text));
        let real = paths::real(&path).unwrap_or_else(|_| path.clone());
        [path, real]
            .iter()
            .all(|path| path_ask(None, &self.within_folder(path)).is_none())
    }

    fn within_folder(&self, path: &Path) -> String {
        let real = self.folder.canonicalize().ok();
        let short = path
            .strip_prefix(self.folder)
            .ok()
            .or_else(|| path.strip_prefix(real.as_deref()?).ok());
        short.unwrap_or(path).to_string_lossy().into_owned()
    }

    fn arguments_ok(&self, dir: &Path, piece: &Piece, words: &[Word]) -> bool {
        words
            .iter()
            .filter(|word| word.from >= piece.to)
            .all(|word| {
                let option = word.text.starts_with('-');
                let value = word.text.split_once('=').map_or("", |(_, value)| value);
                !(option && piece.lang == Lang::Node)
                    && !word.text.contains(['$', '`', '\\', '*', '?', '[', '~'])
                    && self.text_ok(dir, &word.text)
                    && (value.is_empty() || self.text_ok(dir, value))
            })
    }

    fn code_ok(&self, dir: &Path, piece: &Piece, places_files: bool) -> bool {
        readings(&piece.code)
            .iter()
            .all(|code| self.reading_ok(dir, piece.lang, code, places_files))
    }

    fn reading_ok(&self, dir: &Path, lang: Lang, code: &str, places_files: bool) -> bool {
        if code.contains('\r')
            || code.contains('\0')
            || code.chars().any(looks_like_ascii)
            || reaches_out(lang, code)
            || climbs_from_here(code)
        {
            return false;
        }
        let shown = without_slash_marks(&without_id_names(dir, code));
        let texts = literals(&shown);
        texts.len() <= MAX_LITERALS
            && texts.iter().all(|text| self.text_ok(dir, text))
            && !(lang == Lang::Python && imports_from(dir, code, places_files))
    }
}

fn imports_from(dir: &Path, code: &str, places_files: bool) -> bool {
    static IMPORTS: OnceLock<Option<Regex>> = OnceLock::new();
    let Some(re) = IMPORTS
        .get_or_init(|| {
            Regex::new(r"(?m)(?:^|[;:])[ \t]*(?:from[ \t]+([.\w]+)|import[ \t]+([^\n;#]+))").ok()
        })
        .as_ref()
    else {
        return true;
    };
    let mut names = BTreeSet::new();
    for found in re.captures_iter(code) {
        let listed = found.get(1).or_else(|| found.get(2));
        for part in listed.map_or("", |m| m.as_str()).split(',') {
            let name = part.split_whitespace().next().unwrap_or("");
            if name.starts_with(['.', '(', '\\']) {
                return true;
            }
            names.insert(name.split('.').next().unwrap_or("").to_lowercase());
        }
    }
    if names.is_empty() {
        return false;
    }
    if places_files {
        return true;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return true;
    };
    entries.flatten().any(|entry| {
        let file = entry.file_name().to_string_lossy().to_lowercase();
        let stem = file.split('.').next().unwrap_or("");
        let code_file = [".py", ".pyc", ".so"].iter().any(|end| file.ends_with(end));
        names.contains(stem) && (code_file || entry.path().is_dir())
    })
}

fn enter(reach: &Reach, dirs: &mut Vec<PathBuf>, words: &[Word]) -> Option<()> {
    let [_, to] = words else {
        return None;
    };
    if to.text.starts_with(['-', '~']) || to.text.contains(['$', '`', '\\', '*', '?', '[']) {
        return None;
    }
    let mut found = false;
    for dir in dirs.clone() {
        if !reach.inside(&dir, &to.text) {
            return None;
        }
        let next = paths::lexical(&dir.join(&to.text));
        if next.is_dir() {
            found = true;
            if !dirs.contains(&next) {
                dirs.push(next);
            }
        }
    }
    if !found {
        return None;
    }
    (dirs.len() <= MAX_FOLDERS).then_some(())
}

fn places_files(words: &[Word]) -> bool {
    let name = |word: &Word| word.text.rsplit('/').next().unwrap_or("").to_string();
    let places = |at: usize| {
        let program = name(&words[at]);
        let reads = program == "git"
            && words
                .get(at + 1)
                .is_some_and(|word| READS_GIT.contains(&&word.text[..]));
        PLACES_FILES.contains(&&program[..]) && !reads
    };
    if WRAPPERS.contains(&&name(&words[0])[..]) {
        return (0..words.len()).any(places);
    }
    places(0)
}

pub(crate) fn lift(command: &str, reach: &Reach) -> Option<String> {
    if command.contains(INPUT) || command.contains(['\r', '\0']) {
        return None;
    }
    let heredoc = take_heredoc(command)?;
    let (text, body) = match &heredoc {
        Some(found) => (found.rest.as_str(), Some(found.body.as_str())),
        None => (command, None),
    };
    let text = without_quiet_redirects(text);
    let mut dirs = vec![reach.folder.to_path_buf()];
    let (mut rest, mut done, mut lifted) = (String::new(), 0, false);
    let commands = commands(&text)?;
    let places_files = commands.iter().any(|words| places_files(words));
    for words in commands {
        let head = &words[0];
        let sets_variable = head.text == "printf" && words.iter().any(|w| w.text.starts_with("-v"));
        if CHANGES_SHELL.contains(&&head.text[..])
            || STARTS_A_BLOCK.contains(&&head.text[..])
            || head.text.contains(['=', '$', '\\'])
            || sets_variable
        {
            return None;
        }
        if head.text == "cd" {
            enter(reach, &mut dirs, &words)?;
        }
        let Some(piece) = piece(&words, body)? else {
            continue;
        };
        let safe = dirs.iter().all(|dir| {
            reach.code_ok(dir, &piece, places_files) && reach.arguments_ok(dir, &piece, &words)
        });
        if !safe {
            return None;
        }
        rest.push_str(&text[done..piece.from]);
        rest.push_str("cat");
        done = piece.to;
        lifted = true;
    }
    rest.push_str(&text[done..]);
    lifted.then_some(rest)
}

#[cfg(all(test, unix))]
#[path = "inline_code_tests.rs"]
mod tests;
