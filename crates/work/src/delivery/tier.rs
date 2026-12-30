use super::config::{self, State};
use super::model::{FileChange, PullChanges};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub(super) const FLOOR: &str = "
.notchling/** .github/** **/CODEOWNERS **/AGENTS.md **/CLAUDE.md **/.claude/** **/.gitattributes .gitmodules
**/Cargo.toml Cargo.lock **/package.json **/*lock.json **/bun.lock* **/yarn.lock **/pnpm-lock.yaml **/pubspec.*
**/Package.swift **/Package.resolved **/Podfile* **/go.mod **/go.sum **/requirements*.txt **/pyproject.toml
**/Gemfile* **/build.rs **/Dockerfile* **/docker-compose* **/migrations/** deny.toml rust-toolchain.toml
.notchling/delivery.json .github/workflows/** .github/rulesets/** tools/github/** protocol/** crates/protocol/**
docs/notes/** docs/decisions/** docs/policies/** GOVERNANCE.md **/*token* **/*keychain* **/*oauth* **/*credential*
**/*secret* **/*login* crates/engine/src/vault/** crates/engine/src/accounts/** crates/engine/src/consent/**
crates/cluster/src/worker_switch* crates/app/src/accounts/** crates/notchlingd*/src/accounts** crates/notchlingd*/src/vault** crates/notchlingd*/src/switch* crates/notchlingd*/src/switch/**
crates/engine/src/app_update/** crates/app/src/welcome/updates.rs tools/release/** crates/engine/src/delivery/**
crates/engine/src/checks/** crates/core/src/guard/** crates/notchlingd*/src/delivery** crates/notchlingd*/src/checks**
crates/notchlingd*/src/autonomy_* crates/notchlingd/src/daemon/routes_tests.rs crates/notchlingd/src/daemon/wiring_checks.rs crates/notchlingd*/src/bots** crates/engine/src/bots/** tools/guard/** tools/ci/**
tools/check.sh tools/strip_comments.py docs/goals.md docs/rules.md tools/flaky-tests.txt
crates/work/src/delivery/** crates/work/src/bots/** crates/work/src/checks/** crates/work/src/github/**
crates/work/src/release/** crates/notchlingd*/src/github** crates/notchlingd*/src/release**
crates/engine/src/github/** crates/engine/src/forge/** crates/engine/src/delegate/record*
crates/engine/src/delegate/review*
crates/notchlingd/src/daemon/wiring_bots.rs crates/notchlingd-core/src/delegate/claude_seat.rs
crates/engine/src/delegate/*target.rs crates/engine/src/delegate/claude_*
crates/engine/src/delegate/agy_run.rs crates/engine/src/delegate/codex_run.rs
crates/engine/src/delegate/** crates/engine/src/code_host/**
";

const GOLDENS: [&str; 6] = [
    "**/golden/**",
    "**/goldens/**",
    "**/*_golden.json",
    "**/*_golden.png",
    "**/*_golden.txt",
    "**/*.golden",
];
const SKIPS: [&str; 7] = [
    "#[ignore",
    "skip: true",
    "skip: '",
    "skip: \"",
    "@Skip(",
    "@pytest.mark.skip",
    "@unittest.skip",
];
const ASSERTIONS: [&str; 5] = ["assert", "expect(", ".toBe", ".toEqual", "verify("];

pub(super) const DEFAULT_T2: &str = "
GOVERNANCE.md ARCHITECTURE.md SECURITY.md LICENSE CHANGELOG.md docs/goals.md docs/rules.md docs/decisions/**
docs/policies/** docs/notes/** docs/architecture.md docs/agents/** docs/superpowers/** tools/guard/**
tools/agents/** tools/release/** tools/github/** tools/bots/** tools/protocol/** tools/locale/** tools/check.sh
tools/test-python.sh tools/lane.sh tools/gh-bot*.sh tools/bundle-next.sh tools/build-node.sh
tools/strip_comments.py tools/flaky-tests.txt changes/README.md protocol/** vendor/**
crates/engine/src/vault/** crates/engine/src/accounts/** crates/engine/src/install/**
crates/engine/src/consent/** crates/cluster-net/** crates/cluster/src/grant* crates/cluster/src/worker_switch*
crates/cluster/src/invite* crates/engine/src/grant_files_sys.rs crates/transcript/src/control/grant_value.rs crates/notchlingd*/src/accounts** crates/notchlingd*/src/vault**
crates/notchlingd*/src/hook* crates/notchlingd*/src/hook/** crates/notchlingd*/src/install** crates/notchlingd*/src/switch* crates/notchlingd*/src/switch/**
crates/notchlingd*/src/cluster/logins* crates/notchlingd*/src/cluster/join* crates/notchlingd*/src/cluster/invite*
apps/flutter/lib/features/pairing/** locales/*/consent.ftl locales/languages.json crates/engine/src/bots/**
crates/engine/src/github/** crates/engine/src/delivery/** crates/notchlingd*/src/bots**
crates/notchlingd*/src/delivery** crates/app/src/welcome/updates.rs
crates/work/src/delivery/** crates/work/src/bots/** crates/work/src/github/** crates/notchlingd*/src/github**
crates/engine/src/forge/** crates/engine/src/delegate/record* crates/engine/src/delegate/review*
";

pub(super) const ALWAYS: &str = "
.notchling/** .github/** **/CODEOWNERS **/AGENTS.md **/CLAUDE.md **/.claude/** tools/guard/** tools/github/**
tools/release/** docs/goals.md docs/rules.md docs/policies/** docs/notes/** docs/decisions/** GOVERNANCE.md
crates/work/src/delivery/** crates/notchlingd*/src/delivery** crates/notchlingd*/src/autonomy_*
crates/work/src/release/** crates/notchlingd*/src/release** crates/engine/src/github/**
crates/work/src/github/** crates/notchlingd*/src/github** crates/work/src/bots/verify*
crates/work/src/bots/verify*/** crates/work/src/bots/verdict* crates/work/src/bots/verdict*/**
crates/work/src/bots/review* crates/work/src/bots/review*/** crates/work/src/bots/publish*
crates/work/src/bots/publish*/** crates/notchlingd*/src/bots/verify* crates/notchlingd*/src/bots/verify*/**
crates/notchlingd*/src/bots/verdict* crates/notchlingd*/src/bots/verdict*/** crates/notchlingd*/src/bots/review*
crates/notchlingd*/src/bots/review*/** crates/notchlingd*/src/bots/publish*
crates/notchlingd*/src/bots/publish*/** crates/engine/src/forge/** crates/engine/src/delegate/record*
crates/engine/src/delegate/review* crates/notchlingd*/src/switch/**
crates/engine/src/delivery/** crates/notchlingd*/src/switches*
crates/notchlingd/src/daemon/wiring_bots.rs crates/notchlingd-core/src/delegate/claude_seat.rs
crates/engine/src/delegate/*target.rs crates/engine/src/delegate/claude_*
crates/engine/src/delegate/agy_run.rs crates/engine/src/delegate/codex_run.rs
crates/notchlingd*/src/bots/tool_free* crates/engine/src/delegate/** crates/engine/src/code_host/**
";

const DEFAULT_T0: [&str; 5] = [
    "docs/**",
    "!docs/local/**",
    "README.md",
    "locales/**",
    "crates/locale/src/generated/**",
];
const DEFAULT_T0_NEW_ONLY: [&str; 2] = ["changes/*.md", "!changes/README.md"];
const DEFAULT_TESTS: &str = "
crates/*/tests/** crates/**/tests/** crates/**/*_tests.rs crates/**/*_test.rs crates/**/tests.rs
apps/flutter/test/** **/*_test.dart tools/*/tests/**
";
const DEFAULT_GENERATED: [&str; 4] = [
    "Cargo.lock",
    "crates/locale/src/generated/**",
    "**/fixtures/**",
    "**/goldens/**",
];
const T0_LINES: u64 = 300;
const T1_LINES: u64 = 400;
const T1_FILES: u64 = 20;
const T1_COMMITS: u64 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Tier {
    T0,
    T1,
    T2,
}

impl Tier {
    pub fn name(self) -> &'static str {
        match self {
            Tier::T0 => "T0",
            Tier::T1 => "T1",
            Tier::T2 => "T2",
        }
    }

    pub fn parse(text: &str) -> Option<Tier> {
        match text.trim().to_ascii_uppercase().as_str() {
            "T0" => Some(Tier::T0),
            "T1" => Some(Tier::T1),
            "T2" => Some(Tier::T2),
            _ => None,
        }
    }
}

pub fn hard_t2(path: &str) -> bool {
    let floor = globs(&words(FLOOR), true);
    any_folded(&floor, path)
}

pub fn weakens(patch: &str) -> bool {
    let assertion = |body: &str| ASSERTIONS.iter().any(|a| body.contains(a));
    let mut added = 0usize;
    let mut removed = 0usize;
    for line in patch.lines() {
        if let Some(body) = line.strip_prefix('+') {
            if SKIPS.iter().any(|s| body.contains(s)) {
                return true;
            }
            added += usize::from(assertion(body));
        } else if let Some(body) = line.strip_prefix('-') {
            removed += usize::from(assertion(body));
        }
    }
    removed > added
}

pub fn rewrites_golden(path: &str) -> bool {
    any_folded(&globs(&GOLDENS, true), path)
}

#[derive(Clone, Debug)]
struct Glob {
    negate: bool,
    rx: Regex,
}

#[derive(Clone, Debug)]
pub struct Rules {
    floor: Vec<Glob>,
    always: Vec<Glob>,
    t2: Vec<Glob>,
    t0: Vec<Glob>,
    t0_new_only: Vec<Glob>,
    t1: Vec<Glob>,
    rest_t2: bool,
    tests: Vec<Glob>,
    generated: Vec<Glob>,
    t0_lines: u64,
    t1_lines: u64,
    t1_files: u64,
    t1_commits: u64,
    broken: bool,
}

fn fold(text: &str) -> String {
    text.to_lowercase()
}

pub(super) fn glob_regex(glob: &str) -> Option<Regex> {
    let mut out = String::new();
    let mut rest = glob;
    while !rest.is_empty() {
        if let Some(tail) = rest.strip_prefix("**/") {
            out.push_str("(?:.*/)?");
            rest = tail;
        } else if let Some(tail) = rest.strip_prefix("**") {
            out.push_str(".*");
            rest = tail;
        } else if let Some(tail) = rest.strip_prefix('*') {
            out.push_str("[^/]*");
            rest = tail;
        } else if let Some(tail) = rest.strip_prefix('?') {
            out.push_str("[^/]");
            rest = tail;
        } else {
            let c = rest.chars().next()?;
            out.push_str(&regex::escape(&c.to_string()));
            rest = &rest[c.len_utf8()..];
        }
    }
    Regex::new(&format!("(?s)^{out}$")).ok()
}

fn globs<S: AsRef<str>>(list: &[S], folded: bool) -> Vec<Glob> {
    list.iter()
        .filter_map(|g| {
            let g = g.as_ref();
            let (negate, body) = match g.strip_prefix('!') {
                Some(body) => (true, body),
                None => (false, g),
            };
            let body = if folded { fold(body) } else { body.to_string() };
            Some(Glob {
                negate,
                rx: glob_regex(&body)?,
            })
        })
        .collect()
}

pub struct Listed(Vec<Glob>);

impl Listed {
    pub fn has(&self, path: &str) -> bool {
        ordered(&self.0, path)
    }
}

pub fn listed_generated(text: Option<&str>) -> Listed {
    Listed(globs(&config::load(text).config.tiers.generated, false))
}

fn words(text: &str) -> Vec<&str> {
    text.split_whitespace().collect()
}

fn ordered(list: &[Glob], path: &str) -> bool {
    let mut inside = false;
    for g in list {
        if g.rx.is_match(path) {
            inside = !g.negate;
        }
    }
    inside
}

fn any_folded(list: &[Glob], path: &str) -> bool {
    let path = fold(path);
    list.iter().any(|g| !g.negate && g.rx.is_match(&path))
}

fn ends(file: &FileChange) -> Vec<&str> {
    std::iter::once(file.path.as_str())
        .chain(file.previous.as_deref())
        .collect()
}

fn strings(value: Option<&Value>) -> Option<Vec<String>> {
    Some(
        value?
            .as_array()?
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
    )
}

fn count(value: Option<&Value>, default: u64) -> u64 {
    value
        .and_then(Value::as_u64)
        .map_or(default, |n| n.min(default))
}

impl Rules {
    pub fn from_text(text: Option<&str>) -> Rules {
        let Some(text) = text else {
            return Rules::built_in(false);
        };
        let loaded = config::load(Some(text));
        if loaded.state == State::Broken {
            return Rules::built_in(true);
        }
        let Ok(raw) = serde_json::from_str::<Value>(text) else {
            return Rules::built_in(true);
        };
        let tiers = raw.get("tiers");
        let size = raw.get("size");
        let mut rules = Rules::built_in(false);
        let list = |name: &str| strings(tiers.and_then(|t| t.get(name)));
        if let Some(t0) = list("t0") {
            rules.t0 = globs(&t0, false);
        }
        if let Some(new_only) = list("t0NewOnly") {
            rules.t0_new_only = globs(&new_only, false);
        }
        if let Some(tests) = list("tests") {
            rules.tests = globs(&tests, false);
        }
        if let Some(generated) = list("generated") {
            rules.generated = globs(&generated, false);
        }
        if let Some(t1) = list("t1") {
            rules.t1 = globs(&t1, false);
        }
        if let Some(t2) = list("t2") {
            rules.rest_t2 = t2.iter().any(|g| g == "**");
            let t2: Vec<String> = t2
                .into_iter()
                .filter(|g| !g.starts_with('!') && g != "**")
                .collect();
            rules.t2.extend(globs(&t2, true));
        }
        let cap = |name: &str, default: u64| count(size.and_then(|s| s.get(name)), default);
        rules.t0_lines = cap("t0Lines", T0_LINES);
        rules.t1_lines = cap("t1Lines", T1_LINES);
        rules.t1_files = cap("t1Files", T1_FILES);
        rules.t1_commits = cap("t1Commits", T1_COMMITS);
        rules
    }

    fn built_in(broken: bool) -> Rules {
        Rules {
            floor: globs(&words(FLOOR), true),
            always: globs(&words(ALWAYS), true),
            t2: globs(&words(DEFAULT_T2), true),
            t0: globs(&DEFAULT_T0, false),
            t0_new_only: globs(&DEFAULT_T0_NEW_ONLY, false),
            t1: Vec::new(),
            rest_t2: false,
            tests: globs(&words(DEFAULT_TESTS), false),
            generated: globs(&DEFAULT_GENERATED, false),
            t0_lines: T0_LINES,
            t1_lines: T1_LINES,
            t1_files: T1_FILES,
            t1_commits: T1_COMMITS,
            broken,
        }
    }

    pub fn is_test(&self, path: &str) -> bool {
        ordered(&self.tests, path)
    }

    fn new_note_or_test(&self, file: &FileChange) -> bool {
        file.added && (ordered(&self.t0_new_only, &file.path) || self.is_test(&file.path))
    }

    fn weakens_the_proof(&self, file: &FileChange) -> bool {
        let ends = ends(file);
        (!file.added && ends.iter().any(|e| rewrites_golden(e)))
            || ((file.removed || file.weakened) && ends.iter().any(|e| self.is_test(e)))
    }

    pub fn always_waits(&self, files: &[FileChange]) -> bool {
        self.broken
            || files.iter().any(|file| {
                ends(file).iter().any(|e| any_folded(&self.always, e))
                    || self.weakens_the_proof(file)
            })
    }

    fn file_tier(&self, file: &FileChange) -> Tier {
        let ends = ends(file);
        if ends
            .iter()
            .any(|e| any_folded(&self.floor, e) || any_folded(&self.t2, e))
        {
            return Tier::T2;
        }
        if self.weakens_the_proof(file) {
            return Tier::T2;
        }
        if ends.iter().all(|e| ordered(&self.t0, e)) {
            return Tier::T0;
        }
        if !self.t1.is_empty() && ends.iter().all(|e| ordered(&self.t1, e)) {
            return Tier::T1;
        }
        if self.rest_t2 {
            return Tier::T2;
        }
        if self.new_note_or_test(file) || ends.iter().any(|e| self.is_test(e)) {
            return Tier::T0;
        }
        Tier::T1
    }

    pub fn needs_person(&self, path: &str) -> bool {
        self.broken
            || any_folded(&self.floor, path)
            || any_folded(&self.t2, path)
            || (self.rest_t2
                && !ordered(&self.t0, path)
                && !ordered(&self.t1, path)
                && !self.is_test(path))
    }

    pub fn classify(&self, files: &[FileChange], commits: u64) -> Tier {
        if self.broken {
            return Tier::T2;
        }
        let mut lines = 0u64;
        let mut counted = 0u64;
        let mut tier = Tier::T0;
        for file in files {
            tier = tier.max(self.file_tier(file));
            if ordered(&self.generated, &file.path) || self.new_note_or_test(file) {
                continue;
            }
            lines += file.lines;
            counted += 1;
        }
        if tier == Tier::T0 && lines > self.t0_lines {
            tier = Tier::T1;
        }
        if tier == Tier::T1 && (lines > self.t1_lines || counted > self.t1_files) {
            tier = Tier::T2;
        }
        if commits > self.t1_commits {
            tier = Tier::T2;
        }
        tier
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub struct Tally {
    pub t0: u32,
    pub t1: u32,
    pub t2: u32,
}

impl Tally {
    fn add(&mut self, tier: Tier) {
        match tier {
            Tier::T0 => self.t0 += 1,
            Tier::T1 => self.t1 += 1,
            Tier::T2 => self.t2 += 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Moved {
    pub number: u64,
    pub title: String,
    pub from: Tier,
    pub to: Tier,
    pub lines: u64,
    pub files: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Preview {
    pub count: usize,
    pub before: Tally,
    pub after: Tally,
    pub moved: Vec<Moved>,
}

pub fn preview(before: &Rules, after: &Rules, pulls: &[PullChanges]) -> Preview {
    let mut out = Preview {
        count: pulls.len(),
        before: Tally::default(),
        after: Tally::default(),
        moved: Vec::new(),
    };
    for pull in pulls {
        let commits = u64::from(pull.commits);
        let from = before.classify(&pull.files, commits);
        let to = after.classify(&pull.files, commits);
        out.before.add(from);
        out.after.add(to);
        if from != to {
            out.moved.push(Moved {
                number: pull.number,
                title: pull.title.clone(),
                from,
                to,
                lines: pull.files.iter().map(|f| f.lines).sum(),
                files: pull.files.len(),
            });
        }
    }
    out
}
