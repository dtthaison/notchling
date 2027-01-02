use super::ci_runs::{evidence, no_time, test_word};
use super::detect::{commands, is_ci, Scope};
use super::files::{Files, MAX_READ};
use super::model::Evidence;
use super::yaml_tree::{parse, Entry, Kind, Node, MAX_WEIGHT, TEXT_PER_NODE};
use std::collections::{BTreeMap, BTreeSet};

type System = [&'static str; 4];

const GITHUB: &str = ".github/";
const GITLAB: &str = ".gitlab";
const GITLAB_RUNS: &str = "script|before_script|after_script";
const AZURE: &str = "script|bash|pwsh|powershell";
const HOOK_RUNS: &str = "run|script|command|commands|entry|id|args";
const SYSTEMS: &[System] = &[
    [GITHUB, "timeout-minutes", "run", ""],
    [GITLAB, "timeout", GITLAB_RUNS, "include"],
    [".circleci/", "", "run|command", ""],
    ["bitbucket-pipelines", "max-time", "script", "import"],
    ["azure-pipelines", "timeoutInMinutes", AZURE, "template"],
    [".buildkite/", "timeout_in_minutes", "command|commands", ""],
];
const HALF: &str = "no_output_timeout";
const HOLD_JOBS: &str = "jobs|commands|workflows|orbs|pipelines|stages|steps|extends";
const NOT_JOBS: &str = "default|include|stages|types|variables|workflow|image|services|cache|before_script|after_script|spec";
const EXTENDED: &[&str] = &["script", "before_script", "after_script", "run", "trigger"];
const UPLOAD: &str = "buildkite-agent pipeline upload";
const MATRIX: &str = "matrix.";
const GIVEN: &[(&str, &str)] = &[("${{", "}}"), ("<<", ">>"), ("$[[", "]]")];
const MAX_TEMPLATES: usize = 64;
const MAX_VARIANTS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Held {
    Yes,
    Half,
    No,
    Unknown,
}

pub(super) struct Said {
    pub text: Option<String>,
    pub held: Held,
    pub at: Evidence,
}

#[derive(Default)]
pub(super) struct Ci {
    pub said: Vec<Said>,
    pub actions: Vec<String>,
    pub outside: Vec<Evidence>,
}

impl Ci {
    pub fn read(scope: &Scope, files: &dyn Files) -> Ci {
        let mut ci = Ci::default();
        for path in scope.entries.iter().map(|(path, _)| *path) {
            match is_ci(path).then(|| files.read(path, MAX_READ)) {
                Some(Some(text)) => ci.add(path, &text, scope),
                Some(None) => ci.said.push(unknown(evidence(path, 0, ""))),
                None => {}
            }
        }
        ci
    }

    pub fn add(&mut self, path: &str, text: &str, scope: &Scope) {
        let cut = text.len() >= MAX_READ;
        let whole = text.rsplit_once('\n').filter(|_| cut);
        let text = whole.map_or(text, |(whole, _)| whole);
        let lines: Vec<&str> = text.lines().collect();
        let top = evidence(path, 0, lines.first().unwrap_or(&""));
        let Some(docs) = parse(text) else {
            return self.said.push(unknown(top));
        };
        let mut systems = SYSTEMS.iter().filter(|_| is_ci(path));
        let system = systems.find(|[files, ..]| path.starts_with(files));
        let from = self.said.len();
        let mut walk = Walk {
            path,
            lines,
            scope,
            system: *system.unwrap_or(&["", "", HOOK_RUNS, ""]),
            matrix: Matrix::new(),
            orbs: Vec::new(),
            left: 2 * MAX_WEIGHT,
            out: self,
        };
        docs.iter().for_each(|doc| walk.top(doc));
        if cut || walk.left == 0 {
            let said = self.said[from..].iter_mut();
            said.filter(|said| said.held != Held::Yes)
                .for_each(|said| said.held = Held::Unknown);
            self.said.push(unknown(top));
        }
    }
}

fn unknown(at: Evidence) -> Said {
    Said {
        text: None,
        held: Held::Unknown,
        at,
    }
}

fn among(keys: &str, key: &str) -> bool {
    !key.is_empty() && keys.split('|').any(|one| one == key)
}

type Jobs<'n> = BTreeMap<&'n str, &'n Node>;

fn look<'n>(jobs: &Jobs<'n>, job: &'n Node, key: &str) -> Result<Option<&'n Node>, ()> {
    let mut next = vec![Some(job)];
    let mut seen = BTreeSet::new();
    while let Some(job) = next.pop() {
        let job = job.filter(|_| seen.len() < MAX_TEMPLATES).ok_or(())?;
        if let Some(found) = job.get(key) {
            return Ok(Some(found));
        }
        if let Some(named) = job.get("extends") {
            if matches!(named.kind, Kind::Unknown | Kind::Map(_)) {
                return Err(());
            }
            let new = named.texts().into_iter().filter(|name| seen.insert(*name));
            next.extend(new.map(|name| jobs.get(name).copied()));
        }
    }
    Ok(None)
}

fn limit(node: &Node) -> Held {
    match &node.kind {
        Kind::Text(text) if !text.is_empty() && !no_time(text) => Held::Yes,
        Kind::Unknown => Held::Unknown,
        _ => Held::No,
    }
}

type Matrix = BTreeMap<String, Vec<String>>;

fn values(name: &str, node: &Node, out: &mut Matrix) {
    match &node.kind {
        Kind::Text(text) if !text.contains("${{") => {
            out.entry(name.to_string()).or_default().push(text.clone());
        }
        Kind::List(items) => items.iter().for_each(|item| values(name, item, out)),
        _ => {}
    }
    for entry in node.entries() {
        match (name, entry.key.as_str()) {
            ("", "exclude") => {}
            ("", "include") => values("", &entry.value, out),
            ("", key) => values(key, &entry.value, out),
            (name, key) => values(&format!("{name}.{key}"), &entry.value, out),
        }
    }
}

fn filled(command: String, matrix: &Matrix) -> Vec<String> {
    let mut open = vec![command];
    let mut done = Vec::new();
    while let Some(text) = open.pop() {
        let slot = text.match_indices("${{").find_map(|(at, _)| {
            let end = at + text[at..].find("}}")?;
            let name = text[at + 3..end].trim().strip_prefix(MATRIX)?;
            Some((&text[..at], matrix.get(name)?, &text[end + 2..]))
        });
        let room = MAX_VARIANTS.saturating_sub(open.len() + done.len());
        match slot.filter(|(_, values, _)| values.len() <= room) {
            Some((before, values, after)) => {
                let fill = |value: &String| format!("{before}{value}{after}");
                open.extend(values.iter().map(fill));
            }
            None => done.push(text),
        }
    }
    done
}

fn given(command: &str) -> bool {
    GIVEN.iter().any(|(open, close)| {
        let inner = command.strip_prefix(open).and_then(|c| c.split_once(close));
        inner.is_some_and(|(_, rest)| rest.trim().is_empty())
    })
}

struct Walk<'a> {
    path: &'a str,
    lines: Vec<&'a str>,
    scope: &'a Scope<'a>,
    system: System,
    matrix: Matrix,
    orbs: Vec<String>,
    left: usize,
    out: &'a mut Ci,
}

impl Walk<'_> {
    fn at(&self, line: usize) -> Evidence {
        evidence(self.path, line, self.lines.get(line).unwrap_or(&""))
    }

    fn say(&mut self, line: usize, text: Option<String>, held: Held) {
        let at = self.at(line);
        self.out.said.push(Said { text, held, at });
    }

    fn spend(&mut self, text: usize) -> bool {
        self.left = self.left.saturating_sub(1 + text / TEXT_PER_NODE);
        self.left > 0
    }

    fn top(&mut self, top: &Node) {
        let orbs = top.get("orbs").map(Node::entries).unwrap_or_default();
        self.orbs = orbs.iter().map(|orb| orb.key.clone()).collect();
        let whole = top.get("options").map(|all| self.held(all, Held::No));
        let whole = whole.unwrap_or(Held::No);
        if let Some(setup) = top.entry("setup") {
            if setup.value.text() == Some("true") {
                self.say(setup.line, None, Held::Unknown);
            }
        }
        match self.system[0] {
            GITHUB => self.calling(top),
            GITLAB => self.extending(top),
            files if files.is_empty() || top.entries().is_empty() => {
                self.node(top, whole, false);
            }
            _ => {
                let hold = top.entries().iter().filter(|e| among(HOLD_JOBS, &e.key));
                hold.for_each(|entry| self.entry(entry, whole));
            }
        }
    }

    fn calling(&mut self, top: &Node) {
        for job in top.get("jobs").map(Node::entries).unwrap_or_default() {
            if let Some(uses) = job.value.entry("uses") {
                let mut paths = self.scope.entries.iter().map(|(path, _)| *path);
                let file = uses.value.text().and_then(|file| file.strip_prefix("./"));
                match file.map(|file| is_ci(file) && paths.any(|path| path == file)) {
                    Some(true) => {}
                    Some(false) => self.say(uses.line, None, Held::Unknown),
                    None => self.out.outside.push(self.at(uses.line)),
                }
            }
            self.matrix.clear();
            let strategy = job.value.get("strategy");
            if let Some(matrix) = strategy.and_then(|strategy| strategy.get("matrix")) {
                values("", matrix, &mut self.matrix);
            }
            if let Some(steps) = job.value.get("steps") {
                self.node(steps, self.held(&job.value, Held::No), false);
            }
        }
    }

    fn extending(&mut self, top: &Node) {
        let [_, limit_key, runs, pulls_in] = self.system;
        let all = top.entries().iter();
        let jobs: Jobs = all.map(|e| (e.key.as_str(), &*e.value)).collect();
        let usual = |key: &str| {
            let set = jobs.get("default").and_then(|usual| usual.get(key));
            set.or_else(|| jobs.get(key).copied())
        };
        let half = usual(limit_key).is_some_and(|node| limit(node) != Held::No);
        for job in top.entries() {
            if job.key == pulls_in {
                self.say(job.line, None, Held::Unknown);
            }
            let is_job = matches!(job.value.kind, Kind::Map(_)) && !among(NOT_JOBS, &job.key);
            if !is_job || job.key.starts_with('.') {
                continue;
            }
            let held = match look(&jobs, &job.value, limit_key) {
                Err(()) => Held::Unknown,
                Ok(Some(node)) => limit(node),
                Ok(None) if half => Held::Half,
                Ok(None) => Held::No,
            };
            for key in EXTENDED {
                let command = among(runs, key);
                match look(&jobs, &job.value, key) {
                    Err(()) => self.say(job.line, None, held),
                    Ok(own) => {
                        let node = own.or_else(|| usual(key).filter(|_| command));
                        node.into_iter()
                            .for_each(|node| self.node(node, held, command));
                    }
                }
            }
        }
    }

    fn held(&self, map: &Node, from: Held) -> Held {
        let of = |key: &str| map.get(key).map_or(Held::No, limit);
        match (from, of(self.system[1]), of(HALF)) {
            (Held::Yes, _, _) => Held::Yes,
            (Held::No, Held::No, Held::Yes) => Held::Half,
            (from, Held::No, _) => from,
            (_, held, _) => held,
        }
    }

    fn node(&mut self, node: &Node, held: Held, command: bool) {
        if !self.spend(0) {
            return;
        }
        match &node.kind {
            Kind::Text(text) if command => self.command(text, node.line, held),
            Kind::Text(text) => self.orb(text, node.line),
            Kind::List(items) => items.iter().for_each(|i| self.node(i, held, command)),
            Kind::Map(entries) => {
                let held = self.held(node, held);
                entries.iter().for_each(|entry| self.entry(entry, held));
            }
            Kind::Unknown if command => self.say(node.line, None, held),
            Kind::Unknown => {}
        }
    }

    fn entry(&mut self, entry: &Entry, held: Held) {
        let [.., runs, pulls_in] = self.system;
        let key = entry.key.as_str();
        if key == "variables" {
            return;
        }
        if among(pulls_in, key) {
            self.say(entry.line, None, Held::Unknown);
        }
        if let Some(action) = entry.value.text().filter(|_| key == "uses") {
            self.out.actions.push(action.to_string());
            if action.starts_with("./") && test_word(action) {
                self.say(entry.line, None, held);
            }
        }
        self.orb(key, entry.line);
        self.node(&entry.value, held, among(runs, key));
    }

    fn orb(&mut self, name: &str, line: usize) {
        let mut jobs = self
            .orbs
            .iter()
            .filter_map(|orb| name.strip_prefix(orb.as_str()));
        if jobs.any(|job| job.strip_prefix('/').is_some_and(test_word)) {
            self.say(line, None, Held::Unknown);
        }
    }

    fn command(&mut self, text: &str, line: usize, held: Held) {
        for (below, command) in commands(text) {
            for text in filled(command, &self.matrix) {
                if !self.spend(text.len()) {
                    return;
                }
                if text.contains(UPLOAD) {
                    self.say(line + below, None, Held::Unknown);
                }
                for text in text.lines().map(str::trim).filter(|text| !text.is_empty()) {
                    let text = (!given(text)).then(|| text.to_string());
                    self.say(line + below, text, held);
                }
            }
        }
    }
}
