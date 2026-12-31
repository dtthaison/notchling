use super::config::sha256_hex;
use super::runner::{RunResult, Verdict};
use notchling_locale as t;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FILE: &str = "checks/mistakes.json";
pub const DAY_MS: i64 = 86_400_000;
pub const WINDOW_DAYS: i64 = 14;
pub const DECLINE_DAYS: i64 = 30;
pub const CARD_DAYS: i64 = 14;
pub const CODED_THRESHOLD: usize = 3;
pub const UNCODED_THRESHOLD: usize = 5;
pub const MIN_SESSIONS: usize = 2;
pub const MAX_HITS: usize = 50;
pub const MAX_EXAMPLES: usize = 5;
pub const MAX_ROWS: usize = 4_000;
pub const MAX_KEY: usize = 160;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Gate,
    Ci,
    Review,
    Guard,
    Eval,
    Nightly,
    Correction,
    Delegate,
    Own,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Gate => "gate",
            Source::Ci => "ci",
            Source::Review => "review",
            Source::Guard => "guard",
            Source::Eval => "eval",
            Source::Nightly => "nightly",
            Source::Correction => "correction",
            Source::Delegate => "delegate",
            Source::Own => "own",
        }
    }

    pub fn parse(text: &str) -> Option<Source> {
        match text {
            "gate" => Some(Source::Gate),
            "ci" => Some(Source::Ci),
            "review" => Some(Source::Review),
            "guard" => Some(Source::Guard),
            "eval" => Some(Source::Eval),
            "nightly" => Some(Source::Nightly),
            "correction" => Some(Source::Correction),
            "delegate" => Some(Source::Delegate),
            "own" => Some(Source::Own),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Lint,
    Test,
    Ci,
    Review,
    Guard,
    Mutant,
    Fuzz,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Seen,
    Proposed,
    Accepted,
    Ruled,
    Declined,
    Never,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Seen => "seen",
            State::Proposed => "proposed",
            State::Accepted => "accepted",
            State::Ruled => "ruled",
            State::Declined => "declined",
            State::Never => "never",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Print {
    pub key: String,
    pub kind: Kind,
    pub coded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Example {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub at_ms: i64,
    pub session: String,
    pub source: Source,
    #[serde(default)]
    pub example: Example,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub project: String,
    pub fingerprint: String,
    pub kind: Kind,
    pub coded: bool,
    #[serde(default)]
    pub hits: Vec<Hit>,
    #[serde(default)]
    pub state: State,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declined_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builder: Option<Builder>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Builder {
    pub tool: String,
    pub branch: String,
    pub folder: String,
    pub started_ms: i64,
    pub state: BuildState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildState {
    Running,
    Done,
    Failed,
}

fn stamp(rows: &mut BTreeMap<String, Row>, now_ms: i64) -> bool {
    let mut stamped = false;
    for row in rows.values_mut() {
        if row.state == State::Proposed && row.proposed_ms.is_none() {
            row.proposed_ms = Some(now_ms);
            stamped = true;
        }
    }
    stamped
}

pub fn repeats(kept: &Hit, new: &Hit) -> bool {
    kept.session == new.session
        && kept.source == new.source
        && ((kept.at_ms == new.at_ms && kept.example == new.example) || new.source == Source::Gate)
}

pub fn branch_for(fingerprint: &str) -> String {
    let mut slug = String::new();
    for c in fingerprint.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let mut slug = slug.trim_matches('-').to_string();
    slug.truncate(48);
    let slug = slug.trim_end_matches('-');
    let hash = sha256_hex(fingerprint.as_bytes());
    format!("agent/check-{slug}-{}", &hash[..6])
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tally {
    pub count: usize,
    pub sessions: usize,
    pub sources: Vec<Source>,
    pub first_ms: Option<i64>,
    pub last_ms: Option<i64>,
}

pub fn threshold(coded: bool) -> usize {
    if coded {
        CODED_THRESHOLD
    } else {
        UNCODED_THRESHOLD
    }
}

impl Row {
    pub fn tally(&self, now_ms: i64) -> Tally {
        let since = now_ms - WINDOW_DAYS * DAY_MS;
        let recent: Vec<&Hit> = self
            .hits
            .iter()
            .filter(|h| h.at_ms > since && h.at_ms <= now_ms)
            .collect();
        let sessions: BTreeSet<&str> = recent.iter().map(|h| h.session.as_str()).collect();
        let sources: BTreeSet<Source> = self.hits.iter().map(|h| h.source).collect();
        Tally {
            count: recent.len(),
            sessions: sessions.len(),
            sources: sources.into_iter().collect(),
            first_ms: self.hits.iter().map(|h| h.at_ms).min(),
            last_ms: self.hits.iter().map(|h| h.at_ms).max(),
        }
    }

    fn counts_toward_proposals(&self) -> bool {
        let expired = format!("delegate:{}:", crate::delegate_ledger::mistakes::EXPIRED);
        let alarm = format!(
            "notchling:{}:",
            crate::delegate_ledger::own_failures::KILLED_BY_ALARM
        );
        !self.fingerprint.starts_with(&expired) && !self.fingerprint.starts_with(&alarm)
    }

    pub fn due(&self, now_ms: i64) -> bool {
        if !self.counts_toward_proposals() {
            return false;
        }
        let tally = self.tally(now_ms);
        tally.count >= threshold(self.coded) && tally.sessions >= MIN_SESSIONS
    }

    pub fn may_propose(&self, now_ms: i64) -> bool {
        match self.state {
            State::Seen => true,
            State::Declined => self
                .declined_ms
                .is_none_or(|at| now_ms - at >= DECLINE_DAYS * DAY_MS),
            State::Proposed => self
                .proposed_ms
                .is_some_and(|at| now_ms - at >= CARD_DAYS * DAY_MS),
            _ => false,
        }
    }

    pub fn examples(&self) -> Vec<Example> {
        let mut out: Vec<Example> = Vec::new();
        for hit in self.hits.iter().rev() {
            if hit.example == Example::default() || out.contains(&hit.example) {
                continue;
            }
            out.push(hit.example.clone());
            if out.len() == MAX_EXAMPLES {
                break;
            }
        }
        out
    }
}

pub fn normalize(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        let word =
            word.trim_matches(|c: char| matches!(c, '`' | '\'' | '"' | ',' | ';' | '(' | ')'));
        if word.is_empty() {
            continue;
        }
        if is_path(word) {
            out.push("<path>".to_string());
            continue;
        }
        out.push(strip_numbers(word));
    }
    out.join(" ").to_lowercase()
}

fn is_path(word: &str) -> bool {
    let head = word;
    (head.contains('/') || head.contains('\\'))
        && !head.starts_with("http")
        && head.chars().any(|c| c.is_ascii_alphabetic())
}

fn strip_numbers(word: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = word.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '0' && chars.get(i + 1).is_some_and(|c| *c == 'x' || *c == 'X') {
            let mut j = i + 2;
            while j < chars.len() && chars[j].is_ascii_hexdigit() {
                j += 1;
            }
            if j > i + 2 {
                out.push('#');
                i = j;
                continue;
            }
        }
        if chars[i].is_ascii_hexdigit() {
            let mut j = i;
            while j < chars.len() && chars[j].is_ascii_hexdigit() {
                j += 1;
            }
            let run = &chars[i..j];
            let digits = run.iter().any(char::is_ascii_digit);
            let starts_word = i == 0 || !chars[i - 1].is_ascii_alphanumeric();
            let ends_word = j == chars.len() || !chars[j].is_ascii_alphanumeric();
            if digits
                && (run.iter().all(char::is_ascii_digit)
                    || (run.len() >= 7 && starts_word && ends_word))
            {
                if !out.ends_with('#') {
                    out.push('#');
                }
                i = j;
                continue;
            }
            for c in run {
                if c.is_ascii_digit() {
                    if !out.ends_with('#') {
                        out.push('#');
                    }
                } else {
                    out.push(*c);
                }
            }
            i = j;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn clean_code(code: &str) -> String {
    let mut out: String = code
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':' | '.' | '/' | '@'))
        .collect();
    out.truncate(MAX_KEY);
    out
}

pub fn tool_code(tool: &str, code: &str) -> Print {
    Print {
        key: format!("{}:{}", clean_code(tool).to_lowercase(), clean_code(code)),
        kind: Kind::Lint,
        coded: true,
    }
}

pub fn failing_test(tool: &str, name: &str) -> Print {
    let name = strip_test_name(name);
    Print {
        key: format!("{}:{}", clean_code(tool).to_lowercase(), clean_code(&name)),
        kind: Kind::Test,
        coded: true,
    }
}

fn strip_test_name(name: &str) -> String {
    let name = name.trim();
    let name = name.split('[').next().unwrap_or(name);
    name.to_string()
}

pub fn ci_step(job: &str, step: Option<&str>) -> Print {
    let job = normalize(job);
    let key = match step {
        Some(step) => format!("ci:{}/{}", job, normalize(step)),
        None => format!("ci:{job}"),
    };
    Print {
        key: cap(key),
        kind: Kind::Ci,
        coded: true,
    }
}

pub fn guard_rule(rule: &str) -> Print {
    Print {
        key: format!("guard:{}", clean_code(rule)),
        kind: Kind::Guard,
        coded: true,
    }
}

pub fn review_finding(category: &str, rule: Option<&str>, file: Option<&str>) -> Print {
    let category = clean_code(&category.to_lowercase());
    if let Some(rule) = rule.map(str::trim).filter(|r| !r.is_empty()) {
        return Print {
            key: format!("review:{category}:{}", clean_code(rule)),
            kind: Kind::Review,
            coded: true,
        };
    }
    let glob = file.map(file_glob).unwrap_or_else(|| "*".to_string());
    Print {
        key: cap(format!("review:{category}:{glob}")),
        kind: Kind::Review,
        coded: false,
    }
}

pub fn file_glob(file: &str) -> String {
    let file = file.replace('\\', "/");
    let file = file.split(':').next().unwrap_or(&file).to_string();
    let path = Path::new(&file);
    let ext = path.extension().and_then(|e| e.to_str());
    let dir = path
        .parent()
        .map(|p| p.display().to_string())
        .filter(|p| !p.is_empty());
    match (dir, ext) {
        (Some(dir), Some(ext)) => format!("{dir}/*.{ext}"),
        (None, Some(ext)) => format!("*.{ext}"),
        (Some(dir), None) => format!("{dir}/*"),
        (None, None) => "*".to_string(),
    }
}

pub fn generic(step: &str, line: &str) -> Print {
    let hash = sha256_hex(normalize(line).as_bytes());
    Print {
        key: format!("{}:{}", clean_code(step), &hash[..12]),
        kind: Kind::Other,
        coded: false,
    }
}

fn cap(mut key: String) -> String {
    if key.len() > MAX_KEY {
        let mut cut = MAX_KEY;
        while !key.is_char_boundary(cut) {
            cut -= 1;
        }
        key.truncate(cut);
    }
    key
}

pub fn prints_of_output(step: &str, output: &str) -> Vec<(Print, Example)> {
    let mut found: Vec<(Print, Example)> = Vec::new();
    let mut last_place: Option<Example> = None;
    let mut pending: Option<usize> = None;
    for raw in output.lines() {
        let line = raw.trim();
        if let Some(place) = place_of(line) {
            if let Some(index) = pending {
                if found[index].1 == Example::default() {
                    found[index].1 = place.clone();
                }
            }
            last_place = Some(place);
            continue;
        }
        if let Some(code) = clippy_code(line) {
            let print = tool_code("clippy", &code);
            if let Some(index) = pending.filter(|i| found[*i].0.kind == Kind::Other) {
                let example = found[index].1.clone();
                found[index] = (print, example);
            } else {
                found.push((print, last_place.clone().unwrap_or_default()));
            }
            continue;
        }
        let (print, opens) = match line_print(step, line) {
            Some(found_print) => found_print,
            None => continue,
        };
        found.push((print, Example::default()));
        pending = if opens { Some(found.len() - 1) } else { None };
    }
    let mut seen: BTreeSet<String> = BTreeSet::new();
    found.retain(|(p, _)| seen.insert(p.key.clone()));
    found
}

fn line_print(step: &str, line: &str) -> Option<(Print, bool)> {
    if let Some(rest) = line.strip_prefix("error[") {
        let code = rest.split(']').next()?;
        return Some((tool_code("rustc", code), true));
    }
    if let Some(rest) = line.strip_prefix("test ") {
        if let Some(name) = rest.strip_suffix(" ... FAILED") {
            return Some((failing_test("cargo-test", name), false));
        }
    }
    if let Some(rest) = line.strip_prefix("--- FAIL: ") {
        let name = rest.split_whitespace().next()?;
        return Some((failing_test("go-test", name), false));
    }
    if let Some(rest) = line.strip_prefix("FAILED ") {
        let id = rest.split(" - ").next()?.trim();
        let name = id.rsplit("::").next()?;
        return Some((failing_test("pytest", name), false));
    }
    if let Some(at) = line.find(": error TS") {
        let code: String = line[at + 8..]
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        return Some((tool_code("tsc", &code), false));
    }
    if line.starts_with("error:") && !line.starts_with("error: could not compile") {
        return Some((generic(step, line), true));
    }
    None
}

fn place_of(line: &str) -> Option<Example> {
    let rest = line.strip_prefix("--> ")?;
    let mut parts = rest.split(':');
    let file = parts.next()?.trim().to_string();
    let line = parts.next().and_then(|n| n.parse().ok());
    Some(Example {
        run: None,
        file: Some(file),
        line,
    })
}

fn clippy_code(line: &str) -> Option<String> {
    let at = line.find("clippy::")?;
    let code: String = line[at + 8..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .map(|c| if c == '-' { '_' } else { c })
        .collect();
    if code.is_empty() || !(line.contains("#[") || line.contains("help:") || line.contains("note:"))
    {
        return None;
    }
    Some(code)
}

pub fn prints_of_run(result: &RunResult) -> Vec<(Print, Example)> {
    let mut out: Vec<(Print, Example)> = Vec::new();
    for step in &result.steps {
        if !matches!(step.verdict, Verdict::Fail) {
            continue;
        }
        let mut prints = prints_of_output(&step.id, &step.output);
        if prints.is_empty() {
            let line = step
                .output
                .lines()
                .rev()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or("");
            prints.push((generic(&step.id, line), Example::default()));
        }
        out.extend(prints);
    }
    out
}

pub fn from_train(event: &crate::delivery::train::history::Event) -> Option<(Print, Hit)> {
    if event.kind != crate::delivery::train::history::Kind::Ejected {
        return None;
    }
    let reason = event.reason.as_deref()?.trim();
    if reason.is_empty() {
        return None;
    }
    let pr = event.prs.first().copied().unwrap_or(0);
    let hit = Hit {
        at_ms: i64::try_from(event.at).ok()?.saturating_mul(1000),
        session: format!("pr-{pr}"),
        source: Source::Ci,
        example: Example {
            run: event.sha.clone(),
            file: None,
            line: None,
        },
    };
    Some((ci_step(reason, None), hit))
}

pub fn from_guard(row: &notchling_engine::guard::spool::Logged) -> Option<(Print, Hit)> {
    if row.action != "block" || row.rule.trim().is_empty() {
        return None;
    }
    let hit = Hit {
        at_ms: (row.ts * 1000.0) as i64,
        session: row.session.clone(),
        source: Source::Guard,
        example: Example::default(),
    };
    Some((guard_rule(&row.rule), hit))
}

pub fn proposal(fingerprint: &str) -> Option<String> {
    let (tool, code) = fingerprint.split_once(':')?;
    match tool {
        "clippy" => Some(format!("cargo clippy -- -D clippy::{code}")),
        "rustc" => Some(format!("#![deny({code})] or a test that reproduces {code}")),
        "tsc" => Some("\"strict\": true in tsconfig.json".to_string()),
        "eslint" => Some(format!("\"{code}\": \"error\" in the eslint config")),
        "guard" => Some(format!("a check for {code} in the fast set")),
        _ => None,
    }
}

pub fn days_seen(tally: &Tally) -> i64 {
    match (tally.first_ms, tally.last_ms) {
        (Some(first), Some(last)) => ((last - first) / DAY_MS + 1).clamp(1, WINDOW_DAYS),
        _ => 1,
    }
}

pub fn card_detail(row: &Row, now_ms: i64) -> String {
    let tally = row.tally(now_ms);
    let seen =
        t::inbox::mistakes_detail(tally.count as i64, tally.sessions as i64, days_seen(&tally));
    let offer = match proposal(&row.fingerprint) {
        Some(change) => t::inbox::mistakes_proposal(&change),
        None => t::inbox::mistakes_proposal_none().to_string(),
    };
    format!("{seen}\n{offer}")
}

pub fn brief(row: &Row, map: Option<&str>, now_ms: i64) -> String {
    let tally = row.tally(now_ms);
    let mut lines: Vec<String> = vec![
        t::inbox::mistakes_brief_goal(&row.fingerprint, &row.project),
        t::inbox::mistakes_brief_seen(tally.count as i64, tally.sessions as i64, days_seen(&tally)),
    ];
    if let Some(change) = proposal(&row.fingerprint) {
        lines.push(t::inbox::mistakes_brief_proposal(&change));
    }
    let examples = row.examples();
    if !examples.is_empty() {
        lines.push(String::new());
        lines.push(t::inbox::mistakes_brief_examples().to_string());
        for example in examples {
            let mut place = example.file.clone().unwrap_or_default();
            if let Some(line) = example.line {
                place.push_str(&format!(":{line}"));
            }
            if let Some(run) = &example.run {
                place.push_str(&format!(" ({run})"));
            }
            lines.push(format!("- {}", place.trim()));
        }
    }
    lines.push(String::new());
    lines.push(t::inbox::mistakes_brief_accept().to_string());
    lines.push(t::inbox::mistakes_brief_bad().to_string());
    lines.push(t::inbox::mistakes_brief_main().to_string());
    lines.push(t::inbox::mistakes_brief_baseline().to_string());
    lines.push(format!("\n{}", t::inbox::mistakes_brief_commit()));
    if let Some(map) = map {
        lines.push(format!("\n{}", t::inbox::mistakes_brief_map(map)));
    }
    lines.join("\n")
}

static LOCK: Mutex<()> = Mutex::new(());

pub struct Ledger {
    path: PathBuf,
}

pub fn row_id(project: &str, fingerprint: &str) -> String {
    format!("{project}\u{1f}{fingerprint}")
}

impl Ledger {
    pub fn new(data_dir: &Path) -> Ledger {
        Ledger {
            path: data_dir.join(FILE),
        }
    }

    fn read(&self) -> BTreeMap<String, Row> {
        self.load().unwrap_or_default()
    }

    pub fn load(&self) -> Result<BTreeMap<String, Row>, String> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(e) => return Err(e.to_string()),
        };
        let rows: Vec<Row> = serde_json::from_slice(&bytes)
            .map_err(|e| format!("{} does not parse, left as it is: {e}", self.path.display()))?;
        Ok(rows
            .into_iter()
            .map(|r| (row_id(&r.project, &r.fingerprint), r))
            .collect())
    }

    fn write(&self, rows: &BTreeMap<String, Row>) -> Result<(), String> {
        let dir = self
            .path
            .parent()
            .ok_or_else(|| "no folder for the ledger".to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let list: Vec<&Row> = rows.values().collect();
        let text = serde_json::to_vec_pretty(&list).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }

    fn guard(&self) -> std::sync::MutexGuard<'_, ()> {
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn rows(&self, project: Option<&str>) -> Vec<Row> {
        let _held = self.guard();
        self.read()
            .into_values()
            .filter(|r| project.is_none_or(|p| r.project == p))
            .collect()
    }

    pub fn get(&self, project: &str, fingerprint: &str) -> Option<Row> {
        let _held = self.guard();
        self.read().remove(&row_id(project, fingerprint))
    }

    pub fn record(
        &self,
        project: &str,
        print: &Print,
        hit: Hit,
        now_ms: i64,
    ) -> Result<Option<Row>, String> {
        self.add(project, print, hit, Some(now_ms))
    }

    pub fn record_quiet(&self, project: &str, print: &Print, hit: Hit) -> Result<(), String> {
        self.add(project, print, hit, None).map(|_| ())
    }

    pub fn sweep(&self, now_ms: i64) -> Result<Vec<Row>, String> {
        let _held = self.guard();
        let mut rows = self.load()?;
        let mut raised = Vec::new();
        let stamped = stamp(&mut rows, now_ms);
        for row in rows.values_mut() {
            if row.due(now_ms) && row.may_propose(now_ms) {
                row.state = State::Proposed;
                row.proposed_ms = Some(now_ms);
                raised.push(row.clone());
            }
        }
        if stamped || !raised.is_empty() {
            self.write(&rows)?;
        }
        Ok(raised)
    }

    fn add(
        &self,
        project: &str,
        print: &Print,
        hit: Hit,
        now_ms: Option<i64>,
    ) -> Result<Option<Row>, String> {
        let _held = self.guard();
        let mut rows = self.load()?;
        if let Some(now) = now_ms {
            stamp(&mut rows, now);
        }
        let id = row_id(project, &print.key);
        if !rows.contains_key(&id) && rows.len() >= MAX_ROWS {
            evict(&mut rows);
        }
        let row = rows.entry(id).or_insert_with(|| Row {
            project: project.to_string(),
            fingerprint: print.key.clone(),
            kind: print.kind,
            coded: print.coded,
            hits: Vec::new(),
            state: State::Seen,
            card: None,
            rule: None,
            declined_ms: None,
            builder: None,
            proposed_ms: None,
        });
        if row.hits.iter().any(|h| repeats(h, &hit)) {
            return Ok(None);
        }
        row.hits.push(hit);
        if row.hits.len() > MAX_HITS {
            let cut = row.hits.len() - MAX_HITS;
            row.hits.drain(..cut);
        }
        let due = now_ms.is_some_and(|now| row.due(now) && row.may_propose(now));
        if let (true, Some(now)) = (due, now_ms) {
            row.state = State::Proposed;
            row.proposed_ms = Some(now);
        }
        let out = due.then(|| row.clone());
        self.write(&rows)?;
        Ok(out)
    }

    pub fn update<F>(&self, project: &str, fingerprint: &str, change: F) -> Result<Row, String>
    where
        F: FnOnce(&mut Row) -> Result<(), String>,
    {
        let _held = self.guard();
        let mut rows = self.load()?;
        let row = rows
            .get_mut(&row_id(project, fingerprint))
            .ok_or_else(|| "no such fingerprint in the ledger".to_string())?;
        change(row)?;
        let out = row.clone();
        self.write(&rows)?;
        Ok(out)
    }

    pub fn propose(&self, project: &str, fingerprint: &str, now_ms: i64) -> Result<Row, String> {
        self.update(project, fingerprint, |row| match row.state {
            State::Seen | State::Declined | State::Proposed => {
                row.state = State::Proposed;
                row.proposed_ms = Some(now_ms);
                Ok(())
            }
            other => Err(format!("the fingerprint is {}", other.as_str())),
        })
    }

    pub fn set_card(&self, project: &str, fingerprint: &str, card: &str) -> Result<Row, String> {
        self.update(project, fingerprint, |row| {
            row.card = Some(card.to_string());
            Ok(())
        })
    }

    pub fn decline(&self, project: &str, fingerprint: &str, now_ms: i64) -> Result<Row, String> {
        self.update(project, fingerprint, |row| {
            row.state = State::Declined;
            row.declined_ms = Some(now_ms);
            Ok(())
        })
    }

    pub fn never(&self, project: &str, fingerprint: &str) -> Result<Row, String> {
        self.update(project, fingerprint, |row| {
            row.state = State::Never;
            Ok(())
        })
    }

    pub fn accept(&self, project: &str, fingerprint: &str) -> Result<Row, String> {
        self.accept_with(project, fingerprint, |_| None)
    }

    pub fn accept_with<F>(&self, project: &str, fingerprint: &str, plan: F) -> Result<Row, String>
    where
        F: FnOnce(&Row) -> Option<Builder>,
    {
        self.update(project, fingerprint, |row| {
            if matches!(row.state, State::Never | State::Ruled) {
                return Err(format!("the fingerprint is {}", row.state.as_str()));
            }
            if row
                .builder
                .as_ref()
                .is_some_and(|b| b.state == BuildState::Running)
            {
                return Err("a builder is already writing this check".to_string());
            }
            row.state = State::Accepted;
            if let Some(builder) = plan(row) {
                row.builder = Some(builder);
            }
            Ok(())
        })
    }

    pub fn set_builder(
        &self,
        project: &str,
        fingerprint: &str,
        builder: Builder,
    ) -> Result<Row, String> {
        self.update(project, fingerprint, |row| {
            row.builder = Some(builder);
            Ok(())
        })
    }

    pub fn stop_running(&self, reason: &str) -> Result<usize, String> {
        let _held = self.guard();
        let mut rows = self.load()?;
        let mut stopped = 0;
        for row in rows.values_mut() {
            if let Some(builder) = row
                .builder
                .as_mut()
                .filter(|b| b.state == BuildState::Running)
            {
                builder.state = BuildState::Failed;
                builder.error = Some(reason.to_string());
                stopped += 1;
            }
        }
        if stopped > 0 {
            self.write(&rows)?;
        }
        Ok(stopped)
    }

    pub fn ruled(&self, project: &str, fingerprint: &str, rule: &str) -> Result<Row, String> {
        self.update(project, fingerprint, |row| {
            row.state = State::Ruled;
            row.rule = Some(clean_code(rule));
            Ok(())
        })
    }
}

fn evict(rows: &mut BTreeMap<String, Row>) {
    let oldest = rows
        .iter()
        .filter(|(_, r)| r.state == State::Seen)
        .min_by_key(|(_, r)| r.hits.iter().map(|h| h.at_ms).max().unwrap_or(0))
        .map(|(id, _)| id.clone());
    if let Some(id) = oldest {
        rows.remove(&id);
    }
}

pub fn row_json(row: &Row, now_ms: i64) -> serde_json::Value {
    let tally = row.tally(now_ms);
    serde_json::json!({
        "project": row.project,
        "fingerprint": row.fingerprint,
        "kind": row.kind,
        "coded": row.coded,
        "source": tally.sources.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
        "count": tally.count,
        "total": row.hits.len(),
        "sessions": tally.sessions,
        "threshold": threshold(row.coded),
        "first": tally.first_ms,
        "last": tally.last_ms,
        "examples": row.examples(),
        "state": row.state.as_str(),
        "card": row.card,
        "rule": row.rule,
        "declinedMs": row.declined_ms,
        "builder": row.builder,
        "proposal": proposal(&row.fingerprint),
    })
}

#[cfg(test)]
#[path = "ledger_tests.rs"]
mod ledger_tests;
