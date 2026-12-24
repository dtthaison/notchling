#[path = "rules_paths.rs"]
mod rule_paths;
#[path = "rules_shell.rs"]
mod shell;
#[path = "rules_store.rs"]
mod store;

use crate::permission::Verdict;
use crate::secrets::{Env, Masker};
use crate::shell_split::{self, Split};
use crate::tools::{edit_grant, paths, text_of, ONCE};
use globset::{GlobBuilder, GlobMatcher};
use notchling_engine::providers::http_stream::Url;
use regex::Regex;
pub(crate) use rule_paths::comparable;
use rule_paths::{escape, windows_glob, windows_spec, without_streams};
use serde::Serialize;
use serde_json::Value;
use std::path::{Component, Path, PathBuf};
use store::Settings;

pub(crate) use shell::Doubt;
pub use store::Lists;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision<'a> {
    Default,
    Allow,
    Ask,
    Deny(&'a str),
}

enum Pattern {
    Any,
    BashExact(String),
    BashGlob(Regex),
    Path {
        exact: GlobMatcher,
        guard: Vec<GlobMatcher>,
        starts: Vec<PathBuf>,
        sources: Vec<String>,
    },
    Domain(String),
}

struct Rule {
    text: String,
    tool: String,
    pattern: Pattern,
    folder_edit: bool,
}

#[derive(Serialize)]
struct Source {
    file: Option<PathBuf>,
    #[serde(flatten)]
    permissions: Lists,
}

#[derive(Default)]
struct Group {
    allow: Vec<Rule>,
    ask: Vec<Rule>,
    deny: Vec<Rule>,
}

pub(crate) struct Rules {
    folder: PathBuf,
    home: Option<PathBuf>,
    agent_home: PathBuf,
    sources: Vec<Source>,
    group: Group,
    sealed: bool,
}

enum Target<'a> {
    Bare,
    Bash {
        command: &'a str,
        split: Split<'a>,
    },
    Path {
        lexical: PathBuf,
        resolved: Option<PathBuf>,
    },
    Domain(String),
}

pub(crate) struct Check<'a> {
    pub decision: Decision<'a>,
    pub always: Option<String>,
    pub doubt: Option<Doubt<'a>>,
    pub path_denies: Vec<String>,
}

impl Check<'_> {
    pub fn verdict(&self, note: &mut dyn FnMut(&str, &str, Option<&str>)) -> Option<Verdict> {
        match self.decision {
            Decision::Deny(rule) => {
                let reason = format!("A rule denies this: {rule}");
                note("deny", "rule", Some(&reason));
                Some(Verdict::Refused(reason))
            }
            Decision::Allow => {
                note("allow", "rule", None);
                Some(Verdict::Run)
            }
            Decision::Ask | Decision::Default => None,
        }
    }
}

pub(crate) fn validate(text: &str) -> Result<(), String> {
    Rule::parse(text, Path::new("/"), Some(Path::new("/")), false).map(|_| ())
}

pub(crate) fn user_home(env: &dyn Env) -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    env.get(var).map(PathBuf::from).filter(|p| p.is_absolute())
}

pub(crate) fn run_list(
    args: &crate::cli::Args,
    agent_home: &Path,
    env: &dyn Env,
    out: &mut dyn std::io::Write,
    err: &mut dyn std::io::Write,
) -> i32 {
    use crate::cli::{BAD_REQUEST, OK};
    let folder = args
        .folder
        .clone()
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let trusted = args.trust || crate::trust::is_trusted(agent_home, &folder);
    let listed = Rules::load_for(
        agent_home,
        &folder,
        user_home(env).as_deref(),
        &args.rules,
        trusted,
    )
    .and_then(|rules| {
        rules
            .list(args.format == crate::output::Format::Json, out)
            .map_err(|e| e.to_string())
    });
    match listed {
        Ok(()) => OK,
        Err(message) => {
            let _ = writeln!(err, "{}", crate::display::plain(&message));
            BAD_REQUEST
        }
    }
}

impl Rules {
    #[cfg(test)]
    pub(crate) fn load(
        agent_home: &Path,
        folder: &Path,
        home: Option<&Path>,
        flags: &Lists,
    ) -> Result<Self, String> {
        Self::load_for(agent_home, folder, home, flags, true)
    }

    pub(crate) fn denies_read(&self, path: &Path, masker: &Masker) -> bool {
        let input = serde_json::json!({"file_path": path.display().to_string()});
        let check = self.check("Read", &input, false, masker);
        matches!(check.decision, Decision::Deny(_))
    }

    pub(crate) fn load_for(
        agent_home: &Path,
        folder: &Path,
        home: Option<&Path>,
        flags: &Lists,
        trusted: bool,
    ) -> Result<Self, String> {
        let folder = folder
            .canonicalize()
            .map_err(|e| format!("Couldn't open folder {}: {e}", folder.display()))?;
        let home = home.map(|home| home.canonicalize().unwrap_or_else(|_| paths::lexical(home)));
        let agent_home = std::path::absolute(agent_home)
            .map_err(|e| format!("Couldn't open agent home {}: {e}", agent_home.display()))?;
        let mut rules = Self {
            folder,
            home,
            agent_home,
            sources: Vec::new(),
            group: Group::default(),
            sealed: false,
        };
        rules.read(Some(rules.agent_home.join("settings.json")), false, flags)?;
        let saved = trusted
            .then(|| store::folder_file(&rules.agent_home, &rules.folder))
            .flatten();
        rules.read(saved, true, flags)?;
        rules.read(None, false, flags)?;
        Ok(rules)
    }

    pub fn has_saved(agent_home: &Path, folder: &Path) -> bool {
        let folder = folder
            .canonicalize()
            .unwrap_or_else(|_| folder.to_path_buf());
        store::folder_file(agent_home, &folder)
            .and_then(|path| Settings::read(&path).ok())
            .is_some_and(|saved| {
                let lists = &saved.permissions;
                !(lists.allow.is_empty() && lists.ask.is_empty() && lists.deny.is_empty())
            })
    }

    fn read(&mut self, file: Option<PathBuf>, folder: bool, flags: &Lists) -> Result<(), String> {
        let permissions = match &file {
            Some(path) => Settings::read(path)?.permissions,
            None if folder => return Ok(()),
            None => flags.clone(),
        };
        for (list, target, folder_edit) in [
            (&permissions.allow, &mut self.group.allow, folder),
            (&permissions.ask, &mut self.group.ask, false),
            (&permissions.deny, &mut self.group.deny, false),
        ] {
            for text in list {
                let rule = Rule::parse(text, &self.folder, self.home.as_deref(), folder_edit)
                    .map_err(|e| match &file {
                        Some(path) => format!("{}: {e}", path.display()),
                        None => e,
                    })?;
                target.push(rule);
            }
        }
        self.sources.push(Source {
            file,
            permissions: permissions.only_rules(),
        });
        Ok(())
    }

    pub(crate) fn list(&self, json: bool, out: &mut dyn std::io::Write) -> std::io::Result<()> {
        if json {
            return writeln!(out, "{}", serde_json::to_string(&self.sources)?);
        }
        for source in &self.sources {
            let label = source.file.as_ref().map_or_else(
                || "This run".to_string(),
                |path| crate::display::plain(&path.display().to_string()),
            );
            writeln!(out, "{label}")?;
            for (label, list) in [
                ("deny", &source.permissions.deny),
                ("ask", &source.permissions.ask),
                ("allow", &source.permissions.allow),
            ] {
                for rule in list {
                    writeln!(out, "  {label}  {}", crate::display::plain(rule))?;
                }
            }
        }
        Ok(())
    }

    pub(crate) fn check(
        &self,
        tool: &str,
        input: &Value,
        sandboxed: bool,
        masker: &Masker,
    ) -> Check<'_> {
        let target = self.target(tool, input);
        let sandboxed =
            sandboxed && input.get("unsandboxed").and_then(Value::as_bool) != Some(true);
        let sealed = sandboxed && self.sealed;
        let mut decision = self.evaluate(tool, &target, sandboxed);
        let mut doubt = None;
        let mut path_denies = Vec::new();
        if let Target::Bash { command, .. } = &target {
            let denies = self.path_denies();
            if !denies.is_empty() && !matches!(decision, Decision::Deny(_)) {
                match self.shell(command, sealed) {
                    Err(rule) => decision = Decision::Deny(rule),
                    Ok(Some(found)) => {
                        decision = Decision::Ask;
                        doubt = Some(found);
                    }
                    Ok(None) => {}
                }
            }
            if !sealed {
                path_denies = denies;
            }
        }
        let always = if decision == Decision::Default {
            self.always(tool, &target, masker)
                .filter(|rule| masker.mask(rule) == *rule)
        } else {
            None
        };
        Check {
            decision,
            always,
            doubt,
            path_denies,
        }
    }

    fn evaluate(&self, tool: &str, target: &Target, sandboxed: bool) -> Decision<'_> {
        let searches = matches!(tool, "Grep" | "Glob");
        for rule in &self.group.deny {
            if rule.matches(tool, target, &self.folder, false)
                || searches
                    && matches!(rule.pattern, Pattern::Path { .. })
                    && rule.matches("Read", target, &self.folder, false)
            {
                return Decision::Deny(&rule.text);
            }
        }
        if matches!(target, Target::Bash { split, .. } if !split.analysable || !sandboxed)
            || self
                .group
                .ask
                .iter()
                .any(|r| r.matches(tool, target, &self.folder, false))
        {
            return Decision::Ask;
        }
        if let Target::Bash { command, split } = target {
            let rules = self.group.allow.iter().filter(|rule| rule.applies_to(tool));
            let exact_sequence = rules
                .clone()
                .any(|rule| matches!(&rule.pattern, Pattern::BashExact(exact) if exact == command));
            if split
                .parts
                .iter()
                .all(|part| exact_sequence || rules.clone().any(|rule| rule.bash(part)))
            {
                return Decision::Allow;
            }
        } else if self
            .group
            .allow
            .iter()
            .any(|r| r.matches(tool, target, &self.folder, true))
        {
            return Decision::Allow;
        }
        Decision::Default
    }

    pub(crate) fn named_ask(&self, tool: &str, input: &Value) -> bool {
        let target = self.target(tool, input);
        self.group
            .ask
            .iter()
            .any(|r| r.matches(tool, &target, &self.folder, false))
    }

    fn target<'a>(&self, tool: &str, input: &'a Value) -> Target<'a> {
        match tool {
            "Bash" => {
                let command = text_of(input, "command").unwrap_or_default();
                Target::Bash {
                    command,
                    split: shell_split::split(command),
                }
            }
            "Read" | "Edit" | "Write" => {
                text_of(input, "file_path").map_or(Target::Bare, |path| self.path(path))
            }
            "Glob" | "Grep" => self.path(text_of(input, "path").unwrap_or(".")),
            "WebFetch" => text_of(input, "url")
                .and_then(url_domain)
                .map_or(Target::Bare, Target::Domain),
            _ => Target::Bare,
        }
    }

    fn path<'a>(&self, path: &str) -> Target<'a> {
        let lexical = paths::lexical(&self.folder.join(path));
        let resolved = paths::real(&lexical).ok();
        Target::Path { lexical, resolved }
    }

    fn always(&self, tool: &str, target: &Target, masker: &Masker) -> Option<String> {
        let rule = match (tool, target) {
            ("Bash", Target::Bash { command, .. })
                if command.len() <= crate::display::COMMAND_BYTES
                    && command.lines().count() <= crate::display::COMMAND_LINES
                    && masker.mask(command) == *command =>
            {
                let escaped = command.replace('\\', "\\\\").replace('*', "\\*");
                format!("Bash({escaped})")
            }
            (
                "Write" | "Edit",
                Target::Path {
                    lexical,
                    resolved: Some(resolved),
                },
            ) => {
                let given = edit_scope(&self.folder, lexical)?;
                let dir = edit_scope(&self.folder, resolved)?;
                if given != dir {
                    return None;
                }
                let dir = if dir == "." {
                    String::new()
                } else {
                    format!("{}/", escape(&dir, cfg!(windows)))
                };
                format!("Edit({dir}**)")
            }
            _ => return None,
        };
        store::folder_file(&self.agent_home, &self.folder).map(|_| rule)
    }

    pub(crate) fn flag_allows_server(&self, server: &str) -> bool {
        let whole = format!("mcp__{}", server.to_ascii_lowercase());
        let wild = format!("{whole}__*");
        self.sources
            .iter()
            .filter(|source| source.file.is_none())
            .flat_map(|source| source.permissions.allow.iter())
            .any(|rule| {
                let rule = rule.trim().to_ascii_lowercase();
                let rule = rule.strip_suffix("(*)").unwrap_or(&rule).trim_end();
                rule == whole || rule == wild
            })
    }

    pub(crate) fn remember(&mut self, text: &str) -> Result<(), String> {
        let path = store::folder_file(&self.agent_home, &self.folder)
            .ok_or("The folder rules must be stored in the agent home outside the repository.")?;
        let rule = Rule::parse(text, &self.folder, self.home.as_deref(), true)?;
        Settings::allow(&path, text)?;
        self.group.allow.push(rule);
        Ok(())
    }
}

pub(crate) fn remember_answer(
    rules: Option<&mut Rules>,
    rule: Option<String>,
    note: &mut dyn FnMut(&str, &str, Option<&str>),
) -> Verdict {
    let Some((rules, rule)) = rules.zip(rule) else {
        let reason = "The user denied this.";
        note("deny", "terminal", Some(reason));
        return Verdict::Refused(reason.into());
    };
    match rules.remember(&rule) {
        Ok(()) => {
            note("allow", "terminal", Some("saved a folder rule"));
            Verdict::Run
        }
        Err(reason) => {
            note("deny", "terminal", Some(&reason));
            Verdict::Refused(reason)
        }
    }
}

fn edit_scope(folder: &Path, path: &Path) -> Option<String> {
    let (folder, path) = (comparable(folder), comparable(path));
    let relative = path.strip_prefix(folder.as_ref()).ok()?.to_str()?;
    if relative.is_empty() {
        return None;
    }
    let grant = edit_grant("Edit", relative);
    if grant.starts_with(ONCE) {
        return None;
    }
    grant.strip_prefix("Edit:").map(str::to_string)
}

impl Rule {
    fn parse(
        text: &str,
        folder: &Path,
        home: Option<&Path>,
        folder_edit: bool,
    ) -> Result<Self, String> {
        let invalid = || format!("Invalid permission rule: {text}");
        let (tool, spec) = match text.trim().split_once('(') {
            Some((tool, spec)) => (tool, Some(spec.strip_suffix(')').ok_or_else(invalid)?)),
            None => (text.trim(), None),
        };
        let tool = tool.to_ascii_lowercase();
        let stem = tool
            .strip_suffix('*')
            .filter(|stem| stem.starts_with("mcp__") && stem.ends_with("__"));
        let name = stem.unwrap_or(&tool);
        let dashes = name.starts_with("mcp__");
        if name.is_empty()
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || (dashes && c == b'-'))
        {
            return Err(invalid());
        }
        let pattern = match (tool.as_str(), spec) {
            (_, None) => Pattern::Any,
            ("bash", Some(s)) if !s.trim().is_empty() => bash_pattern(s).ok_or_else(invalid)?,
            ("edit" | "write" | "read" | "glob" | "grep", Some(s)) if !s.is_empty() => {
                path_pattern(s, folder, home).ok_or_else(invalid)?
            }
            ("webfetch", Some(s)) => {
                let host = s
                    .strip_prefix("domain:")
                    .and_then(domain)
                    .ok_or_else(invalid)?;
                Pattern::Domain(host)
            }
            _ => return Err(invalid()),
        };
        Ok(Self {
            text: text.to_string(),
            folder_edit: folder_edit && tool == "edit",
            tool,
            pattern,
        })
    }

    fn applies_to(&self, tool: &str) -> bool {
        match self.tool.strip_suffix('*') {
            Some(prefix) => tool
                .get(..prefix.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(prefix)),
            None => {
                self.tool.eq_ignore_ascii_case(tool)
                    || self.tool == "edit" && tool == "Write"
                    || self.covers_server(tool)
            }
        }
    }

    fn server_rule(&self) -> bool {
        self.tool
            .strip_prefix("mcp__")
            .is_some_and(|server| !server.is_empty() && !server.contains("__"))
    }

    fn covers_server(&self, tool: &str) -> bool {
        if !self.server_rule() {
            return false;
        }
        let prefix = format!("{}__", self.tool);
        tool.get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(&prefix))
    }

    fn bash(&self, part: &str) -> bool {
        match &self.pattern {
            Pattern::Any => true,
            Pattern::BashExact(command) => command == part,
            Pattern::BashGlob(pattern) => pattern.is_match(part),
            _ => false,
        }
    }

    fn matches(&self, tool: &str, target: &Target, folder: &Path, allow: bool) -> bool {
        if !self.applies_to(tool) {
            return false;
        }
        if self.folder_edit
            && matches!(target, Target::Path { lexical, resolved } if edit_scope(folder, lexical).is_none()
                || resolved.as_ref().is_none_or(|path| edit_scope(folder, path).is_none()))
        {
            return false;
        }
        match (&self.pattern, target) {
            (Pattern::Any, _) => true,
            (Pattern::BashExact(_) | Pattern::BashGlob(_), Target::Bash { command, split }) => {
                self.bash(command)
                    || split.parts.iter().any(|part| self.bash(part))
                    || split.veto.iter().any(|part| self.bash(part))
            }
            (Pattern::Path { exact, guard, .. }, Target::Path { lexical, resolved }) => {
                let lexical = comparable(lexical);
                let resolved = resolved.as_deref().map(comparable);
                let both = |pattern: &GlobMatcher| {
                    let real = resolved.as_ref().is_some_and(|path| pattern.is_match(path));
                    (pattern.is_match(&lexical), real)
                };
                if allow {
                    both(exact) == (true, true)
                } else {
                    guard.iter().any(|pattern| both(pattern) != (false, false))
                }
            }
            (Pattern::Domain(domain), Target::Domain(host)) => domain == host,
            _ => false,
        }
    }
}

const ANY_CASE: bool = cfg!(any(target_os = "macos", windows));

fn path_glob(pattern: &str, any_case: bool) -> Option<GlobMatcher> {
    GlobBuilder::new(pattern)
        .literal_separator(true)
        .backslash_escape(true)
        .case_insensitive(any_case)
        .build()
        .ok()
        .map(|glob| glob.compile_matcher())
}

fn glob_text(base: &Path, tail: &str) -> Option<String> {
    let base = base.to_str()?;
    if cfg!(windows) {
        return Some(windows_glob(base, tail));
    }
    let absolute = paths::lexical(&Path::new(&escape(base, false)).join(tail));
    absolute.to_str().map(str::to_string)
}

fn real_start(base: &Path, tail: &str) -> Option<String> {
    let whole = paths::lexical(&base.join(tail));
    let parts: Vec<_> = whole.components().collect();
    let shared = whole
        .components()
        .zip(base.components())
        .take_while(|(a, b)| a == b);
    let fixed = shared.count().max(1);
    let wild = |part: &Component<'_>| {
        let name = part.as_os_str().to_string_lossy();
        name.contains(['*', '?', '[', ']', '{', '}']) || (!cfg!(windows) && name.contains('\\'))
    };
    let literal = fixed + parts.iter().skip(fixed).take_while(|p| !wild(p)).count();
    (fixed..=literal).rev().find_map(|n| {
        let start: PathBuf = parts[..n].iter().collect();
        let real = start.canonicalize().ok()?;
        let rest: PathBuf = parts[n..].iter().collect();
        let real = real.to_string_lossy();
        if cfg!(windows) {
            return Some(windows_glob(&real, rest.to_str()?));
        }
        let start = Path::new(&escape(&real, false)).join(rest);
        start.to_str().map(str::to_string)
    })
}

fn literal_starts(base: &Path, tail: &str) -> Vec<PathBuf> {
    let whole = paths::lexical(&base.join(tail));
    let start: PathBuf = whole
        .components()
        .take_while(|part| {
            let name = part.as_os_str().to_string_lossy();
            !name.contains(['*', '?', '[', ']', '{', '}'])
        })
        .collect();
    let real = start.canonicalize().ok().filter(|real| *real != start);
    std::iter::once(start).chain(real).collect()
}

fn path_pattern(spec: &str, folder: &Path, home: Option<&Path>) -> Option<Pattern> {
    let own = cfg!(windows).then(|| windows_spec(spec));
    let spec = own.as_deref().unwrap_or(spec);
    let (base, tail) = if spec == "~" {
        (home?, "")
    } else if let Some(tail) = spec.strip_prefix("~/") {
        (home?, tail)
    } else {
        (folder, spec)
    };
    let absolute = glob_text(base, tail)?;
    let exact = path_glob(&absolute, false)?;
    let mut guard = Vec::new();
    let mut sources = Vec::new();
    for start in std::iter::once(absolute).chain(real_start(base, tail)) {
        let start = if cfg!(windows) {
            without_streams(&start)
        } else {
            start
        };
        let start = start.trim_end_matches('/').to_string();
        if !sources.contains(&start) {
            sources.push(start.clone());
        }
        let below = (!start.ends_with("/*")).then(|| format!("{start}/**"));
        for pattern in std::iter::once(start).chain(below) {
            guard.push(path_glob(&pattern, false)?);
            if ANY_CASE {
                guard.push(path_glob(&pattern, true)?);
            }
        }
    }
    let starts = literal_starts(base, tail);
    Some(Pattern::Path {
        exact,
        guard,
        starts,
        sources,
    })
}

fn bash_pattern(spec: &str) -> Option<Pattern> {
    let mut chars = spec.chars().peekable();
    let mut literal = String::new();
    let mut re = String::from(r"\A");
    let mut wildcard = false;
    while let Some(c) = chars.next() {
        if c == '\\' && chars.peek().is_some_and(|c| matches!(c, '\\' | '*')) {
            literal.push(chars.next()?);
        } else if c == '*' {
            wildcard = true;
            if chars.peek().is_none() && literal.ends_with(' ') {
                literal.pop();
                re.push_str(&regex::escape(&literal));
                re.push_str("(?: (?s:.*))?");
            } else {
                re.push_str(&regex::escape(&literal));
                re.push_str("(?s:.*)");
            }
            literal.clear();
        } else {
            literal.push(c);
        }
    }
    if !wildcard {
        return Some(Pattern::BashExact(literal));
    }
    re.push_str(&regex::escape(&literal));
    re.push_str(r"\z");
    Regex::new(&re).ok().map(Pattern::BashGlob)
}

fn domain(host: &str) -> Option<String> {
    let host = host.strip_suffix('.').unwrap_or(host);
    host.split('.')
        .all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
        .then(|| host.to_ascii_lowercase())
}

fn url_domain(url: &str) -> Option<String> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let url = Url::parse(&format!("{}://{authority}", scheme.to_ascii_lowercase())).ok()?;
    domain(&url.host)
}

#[cfg(test)]
#[path = "rules_tests.rs"]
mod tests;
