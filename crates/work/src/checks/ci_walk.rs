use super::ci_runs::{evidence, no_time, test_runs, test_word, Run};
use super::detect::{commands, is_ci, matches, Scope};
use super::files::{Files, MAX_READ};
use super::lint_runs::{ends_in, joined, Folder, Shell, Step, HOOKED};
use super::model::Evidence;
use super::yaml_tree::{parse, Entry, Kind, Node, MAX_WEIGHT, TEXT_PER_NODE};
use std::collections::{BTreeMap, BTreeSet};

type System = [&'static str; 4];

const GITHUB: &str = ".github/";
const GITLAB: &str = ".gitlab";
const GITLAB_RUNS: &str = "script|before_script|after_script";
const AZURE: &str = "script|bash|pwsh|powershell";
const HOOK_RUNS: &str = "run|script|command|commands";
const PRE_COMMIT: &str = ".pre-commit-config.yaml";
const NARROWS: &str =
    "files|exclude|types|types_or|exclude_types|stages|default_stages|pass_filenames";
const TREES: &str = "*.yml|*.yaml|*.json";
const SOFT: &str = "continue-on-error|continueOnError|allow_failure|soft_fail|on-fail";
const HUSKY: &str = ".husky/";
const GOES_ON: &[&str] = &["", "azure-pipelines"];
const AFTER: &str = "after_script";
const FOLDERS: &[&str] = &["working-directory", "working_directory", "workingDirectory"];
const WITH_RUNS: &str = "command|args";
const CYPRESS: &str = "cypress-io/github-action";
const SCANS: &str = "/Security/*|/Workflows/*|/Jobs/SAST*|/Jobs/Secret-Detection*|/Jobs/Dependency-Scanning*|/Jobs/Container-Scanning*|/Jobs/Code-Quality*";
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
const EXTENDED: &[&str] = &["before_script", "script", "after_script", "run", "trigger"];
const WINDOWS: &str = "windows";
const UPLOAD: &str = "buildkite-agent pipeline upload";
const MATRIX: &str = "matrix.";
const GIVEN: &[(&str, &str)] = &[("${{", "}}"), ("<<", ">>"), ("$[[", "]]")];
const MAX_TEMPLATES: usize = 64;
const MAX_VARIANTS: usize = 256;
const MAX_REFERENCES: usize = 10;
pub(super) const MAX_WALK: usize = 2 * MAX_WEIGHT;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Held {
    Yes,
    Half,
    No,
    Unknown,
}

pub(super) enum What {
    Command(Step),
    Tests,
    Hidden,
}

pub(super) struct Said {
    pub what: What,
    pub held: Held,
    pub at: Evidence,
}

#[derive(Default)]
pub(super) struct Ci {
    pub said: Vec<Said>,
    pub actions: Vec<String>,
    pub given: Vec<Step>,
    pub outside: Vec<Evidence>,
    pub runs: Vec<Run>,
    pub left: usize,
}

impl Ci {
    pub fn of<'s>(scope: &'s Scope, files: &dyn Files) -> &'s Ci {
        scope.walked.get_or_init(|| Ci::read(scope, files))
    }

    pub fn after(other: &Ci) -> Ci {
        let left = other.left;
        Ci {
            left,
            ..Ci::default()
        }
    }

    fn read(scope: &Scope, files: &dyn Files) -> Ci {
        let mut ci = Ci {
            left: MAX_WALK,
            ..Ci::default()
        };
        for path in scope.entries.iter().map(|(path, _)| *path) {
            let text = || files.read(path, MAX_READ).filter(|_| ci.left > 0);
            match is_ci(path).then(text) {
                Some(Some(text)) => ci.add(path, &text, scope),
                Some(None) => ci.said.push(unknown(evidence(path, 0, ""))),
                None => {}
            }
        }
        ci.runs = test_runs(&ci, scope, files);
        ci
    }

    pub fn add(&mut self, path: &str, text: &str, scope: &Scope) {
        let cut = text.len() >= MAX_READ;
        let whole = text.rsplit_once('\n').filter(|_| cut);
        let text = whole.map_or(text, |(whole, _)| whole);
        let lines: Vec<&str> = text.lines().collect();
        let top = evidence(path, 0, lines.first().unwrap_or(&""));
        let tree = matches(TREES, path);
        let Some(docs) = (if tree { parse(text) } else { Some(Vec::new()) }) else {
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
            orbs: BTreeSet::new(),
            jobs: Jobs::new(),
            deep: 0,
            folder: None,
            shell: Shell::ALONE,
            out: self,
        };
        walk.start(false);
        docs.iter().for_each(|doc| walk.top(doc));
        if !tree {
            walk.command(text, 0, Held::No);
        }
        if cut || self.left == 0 {
            let said = self.said[from..].iter_mut();
            said.filter(|said| said.held != Held::Yes)
                .for_each(|said| said.held = Held::Unknown);
            self.said.push(unknown(top));
        }
    }
}

fn unknown(at: Evidence) -> Said {
    Said {
        what: What::Hidden,
        held: Held::Unknown,
        at,
    }
}

fn among(keys: &str, key: &str) -> bool {
    !key.is_empty() && keys.split('|').any(|one| one == key)
}

fn spend(left: &mut usize, cost: usize) -> bool {
    *left = left.saturating_sub(cost);
    *left > 0
}

fn cost(size: usize) -> usize {
    1 + size / TEXT_PER_NODE
}

type Jobs<'n> = BTreeMap<&'n str, &'n Node>;

fn by_key(node: &Node) -> Jobs<'_> {
    let all = node.entries().iter();
    all.map(|e| (e.key.as_str(), &*e.value)).collect()
}

type Looked<'n> = Result<Option<&'n Node>, ()>;

fn look<'n>(jobs: &Jobs<'n>, job: &'n Node, key: &str, left: &mut usize) -> Looked<'n> {
    let mut next = vec![Some(job)];
    let mut seen = BTreeSet::new();
    while let Some(job) = next.pop() {
        let job = job.filter(|_| seen.len() < MAX_TEMPLATES).ok_or(())?;
        if !spend(left, cost(job.entries().len())) {
            return Err(());
        }
        if let Some(found) = job.get(key) {
            return Ok(Some(found));
        }
        if let Some(named) = job.get("extends") {
            let named = match named.kind {
                Kind::Unknown(_) | Kind::Map(_) => return Err(()),
                _ => named.texts(),
            };
            if !spend(left, named.len()) {
                return Err(());
            }
            let new = named.into_iter().filter(|name| seen.insert(*name));
            next.extend(new.map(|name| jobs.get(name).copied()));
        }
    }
    Ok(None)
}

fn limit(node: &Node) -> Held {
    match &node.kind {
        Kind::Text(text) if !text.is_empty() && !no_time(text) => Held::Yes,
        Kind::Unknown(_) => Held::Unknown,
        _ => Held::No,
    }
}

type Matrix = BTreeMap<String, Vec<String>>;

fn values(name: &str, node: &Node, out: &mut Matrix, left: &mut usize) {
    if !spend(left, cost(node.text().map_or(0, str::len))) {
        return;
    }
    match &node.kind {
        Kind::Text(text) if !text.contains("${{") => {
            out.entry(name.to_string()).or_default().push(text.clone());
        }
        Kind::List(items) => items.iter().for_each(|item| values(name, item, out, left)),
        _ => {}
    }
    for entry in node.entries() {
        match (name, entry.key.as_str()) {
            ("", "exclude") => {}
            ("", "include") => values("", &entry.value, out, left),
            ("", key) => values(key, &entry.value, out, left),
            (name, key) => values(&format!("{name}.{key}"), &entry.value, out, left),
        }
    }
}

fn filled(command: &str, matrix: &Matrix, left: &mut usize) -> Vec<String> {
    let mut pieces = command.split("${{");
    let mut all = vec![pieces.next().unwrap_or_default().to_string()];
    for piece in pieces {
        let (name, after) = piece.split_once("}}").unwrap_or_default();
        let values = name.trim().strip_prefix(MATRIX);
        let values = values.and_then(|name| matrix.get(name));
        let Some(values) = values.filter(|v| v.len() * all.len() <= MAX_VARIANTS) else {
            all.iter_mut().for_each(|text| text.extend(["${{", piece]));
            continue;
        };
        let mut more = Vec::new();
        for text in &all {
            for value in values {
                if !spend(left, cost(text.len() + value.len() + after.len())) {
                    return Vec::new();
                }
                more.push([text, value, after].concat());
            }
        }
        all = more;
    }
    all
}

fn only_scans(include: &Node) -> bool {
    let template = include.get("template").and_then(Node::text);
    match &include.kind {
        Kind::List(items) => items.iter().all(|item| only_scans(item)),
        _ => template.is_some_and(|name| matches(SCANS, name)),
    }
}

fn tests_by_itself(step: &Node) -> bool {
    let text = |key: &str| step.get(key).and_then(Node::text);
    let given = |map: &str, key: &str| step.get(map)?.get(key)?.text();
    let cypress = text("uses").is_some_and(|uses| uses.starts_with(CYPRESS));
    (cypress && given("with", "runTests") != Some("false"))
        || (text("task").is_some() && given("inputs", "command") == Some("test"))
}

fn passes(key: &str, value: &Node) -> bool {
    match (key, &value.kind) {
        ("when", _) => value.text() == Some("manual"),
        ("rules", Kind::List(rules)) => rules.iter().any(|rule| lets_pass(rule)),
        ("rules", _) => true,
        _ => among(SOFT, key) && value.text() != Some("false"),
    }
}

fn lets_pass(map: &Node) -> bool {
    map.entries().iter().any(|e| passes(&e.key, &e.value))
}

fn moved_checkout(steps: &Node) -> bool {
    let path = |step: &Node| {
        step.get("checkout")
            .is_some_and(|c| c.get("path").is_some())
    };
    matches!(&steps.kind, Kind::List(steps) if steps.iter().any(|step| path(step)))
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
    orbs: BTreeSet<String>,
    jobs: Jobs<'a>,
    deep: usize,
    folder: Folder,
    shell: Shell,
    out: &'a mut Ci,
}

impl<'a> Walk<'a> {
    fn at(&self, line: usize) -> Evidence {
        evidence(self.path, line, self.lines.get(line).unwrap_or(&""))
    }

    fn folder_of(&self, map: &Node) -> Folder {
        let way = FOLDERS.iter().find_map(|key| map.get(key));
        match (way, map.get("steps")) {
            (_, Some(steps)) if moved_checkout(steps) => None,
            (Some(way), None) => joined("", way.text()?),
            _ => self.folder.clone(),
        }
    }

    fn shell_of(&self, map: &Node) -> Shell {
        let mut shell = self.shell;
        let mut keys = map.entries().iter().map(|entry| &entry.key);
        let narrowed = self.path == PRE_COMMIT && keys.any(|key| among(NARROWS, key));
        shell.soft |= narrowed || lets_pass(map);
        if let Some(name) = map.get("shell").and_then(Node::text) {
            let known = name == "bash" && self.system[0] == GITHUB;
            shell.stops = known || name.contains(" -e");
            shell.pipes = known || name.contains("pipefail");
        }
        shell
    }

    fn start(&mut self, soft: bool) {
        let stops = !GOES_ON.contains(&self.system[0]) || self.path.starts_with(HUSKY);
        self.folder = Some(String::new());
        self.shell = Shell {
            soft,
            stops,
            ..Shell::ALONE
        };
    }

    fn say(&mut self, line: usize, what: What, held: Held) {
        let at = self.at(line);
        self.out.said.push(Said { what, held, at });
    }

    fn top(&mut self, top: &'a Node) {
        let orbs = top.get("orbs").map(Node::entries).unwrap_or_default();
        self.orbs = orbs.iter().map(|orb| orb.key.clone()).collect();
        let whole = top.get("options").map(|all| self.held(all, Held::No));
        let whole = whole.unwrap_or(Held::No);
        if let Some(setup) = top.entry("setup") {
            if setup.value.text() == Some("true") {
                self.say(setup.line, What::Hidden, Held::Unknown);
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

    fn calling(&mut self, top: &'a Node) {
        for job in top.get("jobs").map(Node::entries).unwrap_or_default() {
            if let Some(uses) = job.value.entry("uses") {
                let file = uses.value.text().and_then(|file| file.strip_prefix("./"));
                match file.map(|file| self.scope.ci.iter().any(|path| path == file)) {
                    Some(true) => {}
                    Some(false) => self.say(uses.line, What::Hidden, Held::Unknown),
                    None => self.out.outside.push(self.at(uses.line)),
                }
            }
            let usual = |map: &'a Node| map.get("defaults")?.get("run");
            self.start(lets_pass(&job.value));
            self.matrix.clear();
            let strategy = job.value.get("strategy");
            if let Some(matrix) = strategy.and_then(|strategy| strategy.get("matrix")) {
                values("", matrix, &mut self.matrix, &mut self.out.left);
            }
            let machine = job.value.get("runs-on");
            let machine = machine.map(|on| on.get("labels").unwrap_or(on).texts());
            let machine = machine.unwrap_or_default().join(" ");
            let machines = filled(&machine, &self.matrix, &mut self.out.left);
            let windows = |name: &String| name.to_lowercase().contains(WINDOWS);
            self.shell.stops = !machines.iter().all(windows);
            if let Some(usual) = usual(&job.value).or_else(|| usual(top)) {
                self.folder = self.folder_of(usual);
                self.shell = self.shell_of(usual);
            }
            if let Some(steps) = job.value.get("steps") {
                self.node(steps, self.held(&job.value, Held::No), false);
            }
        }
    }

    fn extending(&mut self, top: &'a Node) {
        let [_, limit_key, runs, pulls_in] = self.system;
        let jobs = by_key(top);
        self.jobs = jobs.clone();
        let default = jobs.get("default").map(|set| by_key(set));
        let default = default.unwrap_or_default();
        let usual = |key: &str| default.get(key).or_else(|| jobs.get(key)).copied();
        let half = usual(limit_key).is_some_and(|node| limit(node) != Held::No);
        for job in top.entries() {
            if job.key == pulls_in && !only_scans(&job.value) {
                self.say(job.line, What::Hidden, Held::Unknown);
            }
            let is_job = matches!(job.value.kind, Kind::Map(_)) && !among(NOT_JOBS, &job.key);
            if !is_job || job.key.starts_with('.') {
                continue;
            }
            let held = match look(&jobs, &job.value, limit_key, &mut self.out.left) {
                Err(()) => Held::Unknown,
                Ok(Some(node)) => limit(node),
                Ok(None) if half => Held::Half,
                Ok(None) => Held::No,
            };
            let mut soft = false;
            for key in ["allow_failure", "when", "rules"] {
                soft |= match look(&jobs, &job.value, key, &mut self.out.left) {
                    Err(()) => true,
                    Ok(None) => false,
                    Ok(Some(node)) => !spend(&mut self.out.left, node.weight) || passes(key, node),
                };
            }
            self.start(soft);
            for key in EXTENDED {
                self.shell.soft = soft || *key == AFTER;
                let command = among(runs, key);
                match look(&jobs, &job.value, key, &mut self.out.left) {
                    Err(()) => self.say(job.line, What::Hidden, held),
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

    fn referred(&mut self, path: &[String]) -> Option<&'a Node> {
        let (job, path) = path.split_first()?;
        let (key, rest) = path.split_first()?;
        let job = self.jobs.get(job.as_str());
        let job = job.filter(|_| self.deep < MAX_REFERENCES)?;
        let found = look(&self.jobs, job, key, &mut self.out.left).ok()??;
        rest.iter().try_fold(found, |node, key| node.get(key))
    }

    fn node(&mut self, node: &'a Node, held: Held, command: bool) {
        if !spend(&mut self.out.left, 1) {
            return;
        }
        match &node.kind {
            Kind::Text(text) if command => self.command(text, node.line, held),
            Kind::Text(text) => self.orb(text, node.line),
            Kind::List(items) => {
                let last = self.shell.last;
                self.shell.last = last && (!command || items.len() < 2);
                items.iter().for_each(|i| self.node(i, held, command));
                self.shell.last = last;
            }
            Kind::Map(entries) => {
                let inside = self.shell_of(node);
                let shell = std::mem::replace(&mut self.shell, inside);
                if let Some(hook) = node.get("id").filter(|_| self.path == PRE_COMMIT) {
                    let words = [node.get("entry").or(Some(hook)), node.get("args")];
                    let words = words.into_iter().flatten().flat_map(Node::texts);
                    let words: Vec<&str> = words.chain([HOOKED]).collect();
                    self.command(&words.join(" "), node.line, held);
                    self.shell = shell;
                    return;
                }
                let held = self.held(node, held);
                let inside = self.folder_of(node);
                let outside = std::mem::replace(&mut self.folder, inside);
                if tests_by_itself(node) {
                    self.say(node.line, What::Tests, held);
                }
                entries.iter().for_each(|entry| self.entry(entry, held));
                self.folder = outside;
                self.shell = shell;
            }
            Kind::Unknown(path) if command => match self.referred(path) {
                Some(named) => {
                    self.deep += 1;
                    self.node(named, held, command);
                    self.deep -= 1;
                }
                None => self.say(node.line, What::Hidden, held),
            },
            Kind::Unknown(_) => {}
        }
    }

    fn entry(&mut self, entry: &'a Entry, held: Held) {
        let [.., runs, pulls_in] = self.system;
        let key = entry.key.as_str();
        if key == "variables" {
            return;
        }
        if among(pulls_in, key) {
            self.say(entry.line, What::Hidden, Held::Unknown);
        }
        if let Some(action) = entry.value.text().filter(|_| key == "uses") {
            self.out.actions.push(action.to_string());
            if action.starts_with("./") && test_word(action) {
                self.say(entry.line, What::Hidden, held);
                if held == Held::Yes {
                    self.say(entry.line, What::Tests, held);
                }
            }
        }
        if key == "with" && self.system[0] == GITHUB {
            let given = entry.value.entries().iter();
            let given = given.filter(|given| among(WITH_RUNS, &given.key));
            let given = given.filter_map(|given| given.value.text());
            let folder = self.folder_of(&entry.value);
            let given = given.flat_map(commands).map(|(_, line)| Step {
                file: self.path.to_string(),
                folder: folder.clone(),
                line,
                shell: self.shell,
            });
            self.out.given.extend(given);
        }
        self.orb(key, entry.line);
        self.node(&entry.value, held, among(runs, key));
    }

    fn orb(&mut self, name: &str, line: usize) {
        let job = name.split_once('/');
        if job.is_some_and(|(orb, job)| self.orbs.contains(orb) && test_word(job)) {
            self.say(line, What::Hidden, Held::Unknown);
        }
    }

    fn command(&mut self, text: &str, line: usize, held: Held) {
        let all = commands(text);
        let end = all.iter().rposition(|(_, line)| !line.trim().is_empty());
        let last = self.shell.last;
        let mut inside = Shell::ALONE;
        for (at, (below, command)) in all.into_iter().enumerate() {
            self.shell = self.shell.after(&command);
            self.shell.last = last && Some(at) == end;
            inside = inside.after(&command);
            let mut shell = self.shell;
            if self.system[0] == GITLAB && (Some(at) != end || command.contains(';')) {
                shell.stops &= inside.stops;
            }
            for text in filled(&command, &self.matrix, &mut self.out.left) {
                if !spend(&mut self.out.left, cost(text.len())) {
                    return;
                }
                if text.contains(UPLOAD) {
                    self.say(line + below, What::Hidden, Held::Unknown);
                }
                for text in text.lines().map(str::trim).filter(|text| !text.is_empty()) {
                    let what = match given(text) {
                        true => What::Hidden,
                        false => What::Command(Step {
                            file: self.path.to_string(),
                            folder: self.folder.clone(),
                            line: text.to_string(),
                            shell,
                        }),
                    };
                    self.say(line + below, what, held);
                }
            }
            let folder = self.folder.take();
            self.folder = ends_in(folder, &command);
        }
        self.shell.last = last;
    }
}
