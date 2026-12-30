use super::dedupe::fold;
use super::publish::Failure;
use super::publish_ledger::{ResultRef, Row};
use super::publish_text::check_text;
use super::review::{Finding, Findings, Severity, Verdict};
use super::{BotStore, StoreError};
use crate::github::scrub::scrub;
use crate::github::write::{repo_path, AppClient, Token};
use crate::github::{Error, GitHub, Page, Repo, TimelinePage};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::forge::links;
use notchling_engine::store;
use notchling_locale as t;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub const EVENT: &str = "COMMENT";
pub const MAX_INLINE: usize = 20;
pub const MAX_COMMENT: usize = 300;
pub const MAX_RULES: usize = 32 * 1024;
pub const RULES_FILE: &str = "AGENTS.md";
pub const NEAR_LINES: u32 = 10;
pub const EVERY_DEFAULT: u32 = 5;
pub const EVERY_MIN: u32 = 5;
pub const EVERY_MAX: u32 = 60;
pub const POST_DAILY_CAP: u32 = 30;
const MAX_RULES_PATH: usize = 200;
const TIMELINE_PAGES: u32 = 10;
const TIMELINE_MAX_PAGE: u32 = 50;
const REVIEW_PAGES: u32 = 10;
const SPOT_LINES: u32 = 3;
const FULL_PAGE: usize = 100;
const SETTINGS_KEY: &str = "bots.review.settings:";
const POST_KEY: &str = "bots.review.post:";
const MEMO_KEY: &str = "bots.review.memo:";
const POLLED_KEY: &str = "bots.review.polled:";
const DB: Failure = Failure::Failed("ledger");
const QUOTA: &str = "reviews";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReviewSettings {
    pub every_minutes: u32,
    pub post: bool,
    pub rules_file: String,
}

impl Default for ReviewSettings {
    fn default() -> Self {
        Self {
            every_minutes: EVERY_DEFAULT,
            post: false,
            rules_file: RULES_FILE.into(),
        }
    }
}

pub fn valid_rules_file(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_RULES_PATH
        && !path.starts_with('/')
        && !path.chars().any(|c| c.is_control() || c == '\\')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != ".." && part != ".")
}

impl ReviewSettings {
    pub fn check(&self) -> Result<(), &'static str> {
        if !(EVERY_MIN..=EVERY_MAX).contains(&self.every_minutes) {
            return Err("every");
        }
        if !valid_rules_file(&self.rules_file) {
            return Err("rules_file");
        }
        Ok(())
    }

    pub fn narrower_than(&self, before: &ReviewSettings) -> bool {
        (!self.post || before.post)
            && self.every_minutes >= before.every_minutes
            && self.rules_file == before.rules_file
    }

    pub fn every_ms(&self) -> i64 {
        i64::from(self.every_minutes) * 60_000
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PostRecord {
    pub state: String,
    pub reason: Option<String>,
    pub review_url: Option<String>,
    pub fixed: u32,
    pub fixed_since: Option<String>,
    pub changed_ms: i64,
    pub tries: u32,
    pub next_ms: i64,
    pub settled: bool,
}

impl PostRecord {
    pub fn posted(&self) -> bool {
        self.state == "posted"
    }

    pub fn open(&self) -> bool {
        !self.posted() && self.state != "off"
    }

    pub fn due(&self, now: i64) -> bool {
        self.open() && !self.settled && self.next_ms <= now
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    pub file: String,
    pub line: u32,
    pub hash: String,
    pub claim: String,
    #[serde(default)]
    pub spot: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeadMemo {
    pub sha: String,
    pub findings: Vec<Seen>,
    pub files: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffMap {
    pub added: BTreeMap<String, BTreeSet<u32>>,
    pub patches: BTreeMap<String, String>,
    pub right: BTreeMap<String, Vec<(u32, String)>>,
}

impl DiffMap {
    pub fn changed(&self, file: &str, line: u32) -> bool {
        self.added
            .get(file)
            .is_some_and(|lines| lines.contains(&line))
    }

    pub fn spot(&self, file: &str, line: u32) -> Vec<String> {
        self.right
            .get(file)
            .map(|lines| {
                lines
                    .iter()
                    .filter(|(n, _)| n.abs_diff(line) <= SPOT_LINES)
                    .map(|(_, hash)| hash.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn still_has(&self, file: &str, spot: &[String]) -> bool {
        let Some(lines) = self.right.get(file) else {
            return false;
        };
        let hashes: Vec<&String> = lines.iter().map(|(_, hash)| hash).collect();
        hashes
            .windows(spot.len())
            .any(|window| window.iter().zip(spot).all(|(a, b)| *a == b))
    }
}

fn line_hash(text: &str) -> String {
    sha256_hex(text.trim_end().as_bytes())[..12].to_string()
}

fn hunk_start(header: &str) -> u32 {
    header
        .split_whitespace()
        .find_map(|part| part.strip_prefix('+'))
        .and_then(|part| part.split(',').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(1)
}

pub fn diff_map(diff: &str) -> DiffMap {
    let mut map = DiffMap::default();
    let mut file: Option<String> = None;
    let mut patch = String::new();
    let mut right = 0u32;
    let mut in_hunk = false;
    let flush = |map: &mut DiffMap, file: &Option<String>, patch: &str| {
        if let Some(path) = file {
            map.patches
                .insert(path.clone(), sha256_hex(patch.as_bytes()));
        }
    };
    for line in diff.lines() {
        if line.starts_with("diff --git ") {
            flush(&mut map, &file, &patch);
            file = None;
            patch.clear();
            in_hunk = false;
            continue;
        }
        if !in_hunk {
            if let Some(path) = line.strip_prefix("+++ ") {
                file = path.strip_prefix("b/").map(str::to_string);
                continue;
            }
        }
        if line.starts_with("@@") {
            right = hunk_start(line);
            in_hunk = true;
            patch.push_str(line);
            patch.push('\n');
            continue;
        }
        if !in_hunk {
            continue;
        }
        patch.push_str(line);
        patch.push('\n');
        match line.chars().next() {
            Some(first @ ('+' | ' ')) => {
                if let Some(path) = &file {
                    if first == '+' {
                        map.added.entry(path.clone()).or_default().insert(right);
                    }
                    map.right
                        .entry(path.clone())
                        .or_default()
                        .push((right, line_hash(&line[1..])));
                }
                right += 1;
            }
            None => {
                if let Some(path) = &file {
                    map.right
                        .entry(path.clone())
                        .or_default()
                        .push((right, line_hash("")));
                }
                right += 1;
            }
            _ => {}
        }
    }
    flush(&mut map, &file, &patch);
    map
}

pub fn claim_hash(claim: &str) -> String {
    sha256_hex(fold(claim).as_bytes())[..16].to_string()
}

pub fn memo(sha: &str, findings: &Findings, diff: &DiffMap) -> HeadMemo {
    HeadMemo {
        sha: sha.into(),
        findings: findings
            .findings
            .iter()
            .map(|f| Seen {
                file: f.file.clone(),
                line: f.line,
                hash: claim_hash(&f.claim),
                claim: f.claim.clone(),
                spot: diff.spot(&f.file, f.line),
            })
            .collect(),
        files: diff.patches.clone(),
    }
}

pub fn fixed(before: &HeadMemo, diff: &DiffMap, now: &Findings) -> Vec<Seen> {
    before
        .findings
        .iter()
        .filter(|old| {
            let changed = if old.spot.is_empty() {
                diff.patches.get(&old.file) != before.files.get(&old.file)
            } else {
                !diff.still_has(&old.file, &old.spot)
            };
            changed
                && !now.findings.iter().any(|f| {
                    f.file == old.file
                        && f.line.abs_diff(old.line) <= NEAR_LINES
                        && claim_hash(&f.claim) == old.hash
                })
        })
        .cloned()
        .collect()
}

pub fn sha7(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineComment {
    pub path: String,
    pub line: u32,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewPlan {
    pub body: String,
    pub flat: String,
    pub comments: Vec<LineComment>,
    pub fixed: u32,
    pub fixed_since: Option<String>,
}

pub struct PlanMeta<'a> {
    pub number: u64,
    pub head_sha: &'a str,
    pub model: &'a str,
    pub login: &'a str,
    pub rules_missing: Option<&'a str>,
    pub rules_unreadable: Option<&'a str>,
    pub left_out: &'a [String],
    pub cut: bool,
    pub unread: bool,
}

fn rank(severity: Severity) -> u8 {
    match severity {
        Severity::High => 0,
        Severity::Medium => 1,
        Severity::Low => 2,
    }
}

fn item(f: &Finding, own: u64) -> String {
    let line = t::github::comments_review_item(
        &scrub(&f.file, MAX_COMMENT, Some(own)),
        &f.line.to_string(),
        f.severity.as_str(),
        &scrub(&f.claim, MAX_COMMENT, Some(own)),
    );
    format!("- {line}")
}

const LEFT_NAMED: usize = 5;

fn left_line(left: &[String], cut: bool, own: Option<u64>) -> Option<String> {
    let names = left
        .iter()
        .take(LEFT_NAMED)
        .map(|file| format!("`{}`", scrub(file, MAX_COMMENT, own)))
        .collect::<Vec<_>>()
        .join(", ");
    let more = left.len().saturating_sub(LEFT_NAMED);
    Some(match (cut, left.is_empty()) {
        (false, true) => return None,
        (true, true) => t::github::comments_review_left_cut_only().to_string(),
        (true, false) => t::github::comments_review_left_cut(&names),
        (false, false) if more == 0 => t::github::comments_review_left(&names),
        (false, false) => t::github::comments_review_left_more(&names, &more.to_string()),
    })
}

pub fn plan(
    meta: &PlanMeta<'_>,
    found: &Findings,
    diff: &DiffMap,
    before: Option<&HeadMemo>,
) -> ReviewPlan {
    let own = Some(meta.number);
    let mut ordered: Vec<&Finding> = found.findings.iter().collect();
    ordered.sort_by_key(|f| rank(f.severity));
    let mut comments = Vec::new();
    let mut inline = Vec::new();
    let mut off_diff = Vec::new();
    let mut over = Vec::new();
    for f in ordered {
        if !diff.changed(&f.file, f.line) {
            off_diff.push(f);
        } else if comments.len() < MAX_INLINE {
            let text = t::github::comments_review_comment(f.severity.as_str(), &f.claim);
            comments.push(LineComment {
                path: f.file.clone(),
                line: f.line,
                body: scrub(&text, MAX_COMMENT, own),
            });
            inline.push(f);
        } else {
            over.push(f);
        }
    }
    let unseen = |file: &str| {
        meta.left_out.iter().any(|left| left == file)
            || (meta.cut && !diff.patches.contains_key(file))
    };
    let gone = before.filter(|b| b.sha != meta.head_sha).map(|b| {
        let mut gone = fixed(b, diff, found);
        gone.retain(|g| !unseen(&g.file));
        (b.sha.clone(), gone)
    });
    let verdict = if !found.findings.is_empty() {
        t::github::comments_review_has().to_string()
    } else if found.verdict != Verdict::Merge {
        t::github::comments_review_no_place().to_string()
    } else if meta.unread || meta.cut {
        t::github::comments_review_partial().to_string()
    } else {
        t::github::comments_review_good().to_string()
    };
    let count = |s| found.count(s).to_string();
    let mut lines = vec![
        verdict,
        t::github::comments_review_counts(
            &count(Severity::High),
            &count(Severity::Medium),
            &count(Severity::Low),
        ),
        t::github::comments_review_head(sha7(meta.head_sha), &scrub(meta.model, 80, own)),
    ];
    if let Some(file) = meta.rules_missing {
        lines.push(t::github::comments_review_no_rules(&scrub(
            file,
            MAX_COMMENT,
            own,
        )));
    }
    if let Some(file) = meta.rules_unreadable {
        lines.push(t::github::comments_review_rules_unreadable(&scrub(
            file,
            MAX_COMMENT,
            own,
        )));
    }
    lines.extend(left_line(meta.left_out, meta.cut, own));
    let mut fixed_count = 0;
    let mut fixed_since = None;
    if let Some((sha, gone)) = &gone {
        if !gone.is_empty() {
            fixed_count = gone.len() as u32;
            fixed_since = Some(sha.clone());
            lines.push(String::new());
            lines.push(t::github::comments_review_fixed(
                sha7(sha),
                &gone.len().to_string(),
            ));
            for g in gone {
                lines.push(format!(
                    "- {}",
                    t::github::comments_review_fixed_item(
                        &scrub(&g.file, MAX_COMMENT, own),
                        &g.line.to_string(),
                        &scrub(&g.claim, MAX_COMMENT, own),
                    )
                ));
            }
        }
    }
    if !off_diff.is_empty() {
        lines.push(String::new());
        lines.push(t::github::comments_review_other().to_string());
        lines.extend(off_diff.iter().map(|f| item(f, meta.number)));
    }
    if !over.is_empty() {
        lines.push(String::new());
        lines.push(t::github::comments_review_more().to_string());
        lines.extend(over.iter().map(|f| item(f, meta.number)));
    }
    let footer = t::github::comments_review_footer(meta.login);
    let mut flat = lines.clone();
    if !inline.is_empty() {
        flat.push(String::new());
        flat.push(t::github::comments_review_inline().to_string());
        flat.extend(inline.iter().map(|f| item(f, meta.number)));
    }
    for text in [&mut lines, &mut flat] {
        text.push(String::new());
        text.push(footer.clone());
    }
    ReviewPlan {
        body: lines.join("\n"),
        flat: flat.join("\n"),
        comments,
        fixed: fixed_count,
        fixed_since,
    }
}

pub fn rules_text(raw: &str) -> String {
    let mut end = MAX_RULES.min(raw.len());
    while !raw.is_char_boundary(end) {
        end -= 1;
    }
    raw[..end].to_string()
}

fn timeline_page(
    github: &dyn GitHub,
    repo: &Repo,
    number: u64,
    page: u32,
) -> Result<TimelinePage, Error> {
    match github.issue_timeline(repo, number, page)? {
        Page::Fresh { value, .. } => Ok(value),
        Page::NotModified { .. } => Err(Error::Unreadable("the timeline")),
    }
}

fn last_word(page: &TimelinePage, label: &str) -> Option<Option<String>> {
    page.events
        .iter()
        .rev()
        .filter(|e| e.label.as_deref() == Some(label))
        .find_map(|e| match e.event.as_str() {
            "labeled" => Some(e.actor.clone()),
            "unlabeled" => Some(None),
            _ => None,
        })
}

pub fn labeled_by(
    github: &dyn GitHub,
    repo: &Repo,
    number: u64,
    label: &str,
    allowed: &dyn Fn(&str) -> bool,
) -> Result<bool, Error> {
    let mut pages = BTreeMap::new();
    let first = timeline_page(github, repo, number, 1)?;
    let mut last = 1;
    if first.count >= FULL_PAGE {
        if let Some(end) = first.last {
            last = end.clamp(1, TIMELINE_MAX_PAGE);
        } else {
            for page in 2..=TIMELINE_MAX_PAGE {
                let value = timeline_page(github, repo, number, page)?;
                let full = value.count >= FULL_PAGE;
                pages.insert(page, value);
                last = page;
                if !full {
                    break;
                }
            }
        }
    }
    pages.insert(1, first);
    let oldest = last.saturating_sub(TIMELINE_PAGES - 1).max(1);
    for page in (oldest..=last).rev() {
        let value = match pages.remove(&page) {
            Some(value) => value,
            None => timeline_page(github, repo, number, page)?,
        };
        if let Some(word) = last_word(&value, label) {
            return Ok(word.is_some_and(|actor| allowed(&actor)));
        }
    }
    Ok(false)
}

fn key_of(kind: &str, project: &str, rest: &str) -> String {
    format!("{kind}{project}:{}", rest.to_ascii_lowercase())
}

fn pull_ref(repo: &str, pull: u64) -> String {
    format!("{repo}#{pull}")
}

impl BotStore {
    fn read_meta<T: serde::de::DeserializeOwned>(
        &self,
        key: &str,
    ) -> Result<Option<T>, StoreError> {
        let found = store::meta(&self.lock(), key).map_err(StoreError::Db)?;
        Ok(found.and_then(|text| serde_json::from_str(&text).ok()))
    }

    fn write_meta<T: Serialize>(&self, key: &str, value: &T) -> Result<(), StoreError> {
        let text = serde_json::to_string(value).map_err(|e| StoreError::Db(e.to_string()))?;
        store::set_meta(&self.lock(), key, &text).map_err(StoreError::Db)
    }

    pub fn review_settings(&self, project: &str) -> Result<ReviewSettings, StoreError> {
        Ok(self
            .read_meta::<ReviewSettings>(&format!("{SETTINGS_KEY}{project}"))?
            .filter(|s| s.check().is_ok())
            .unwrap_or_default())
    }

    pub fn put_review_settings(&self, project: &str, s: &ReviewSettings) -> Result<(), StoreError> {
        self.write_meta(&format!("{SETTINGS_KEY}{project}"), s)
    }

    pub fn review_post(
        &self,
        project: &str,
        repo: &str,
        pull: u64,
        sha: &str,
    ) -> Result<Option<PostRecord>, StoreError> {
        self.read_meta(&key_of(
            POST_KEY,
            project,
            &format!("{}:{sha}", pull_ref(repo, pull)),
        ))
    }

    pub fn put_review_post(
        &self,
        project: &str,
        repo: &str,
        pull: u64,
        sha: &str,
        r: &PostRecord,
    ) -> Result<(), StoreError> {
        self.write_meta(
            &key_of(
                POST_KEY,
                project,
                &format!("{}:{sha}", pull_ref(repo, pull)),
            ),
            r,
        )
    }

    pub fn review_memo(
        &self,
        project: &str,
        repo: &str,
        pull: u64,
    ) -> Result<Option<HeadMemo>, StoreError> {
        self.read_meta(&key_of(MEMO_KEY, project, &pull_ref(repo, pull)))
    }

    pub fn put_review_memo(
        &self,
        project: &str,
        repo: &str,
        pull: u64,
        m: &HeadMemo,
    ) -> Result<(), StoreError> {
        self.write_meta(&key_of(MEMO_KEY, project, &pull_ref(repo, pull)), m)
    }

    pub fn review_polled(&self, project: &str) -> Result<i64, StoreError> {
        Ok(self
            .read_meta::<i64>(&format!("{POLLED_KEY}{project}"))?
            .unwrap_or(0))
    }

    pub fn set_review_polled(&self, project: &str, at_ms: i64) -> Result<(), StoreError> {
        self.write_meta(&format!("{POLLED_KEY}{project}"), &at_ms)
    }

    fn review_intent(
        &self,
        p: &ReviewPublisher<'_>,
        key: &str,
        item: &str,
        target: &str,
        recovered: bool,
    ) -> Result<Row, Failure> {
        let (organization, project, sha, now) = (p.organization, p.project, p.head_sha, p.now);
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|_| DB)?;
        let old = tx
            .query_row(
                "SELECT key,item,action,target,state,sha,number,url,created_ms,error FROM bot_publishes WHERE key=?1",
                [key],
                super::publish_ledger::read,
            )
            .optional()
            .map_err(|_| DB)?;
        if let Some(row) = old {
            return Ok(row);
        }
        if !recovered
            && !Self::reserve_quota(
                &tx,
                &format!("review-post:{project}"),
                QUOTA,
                POST_DAILY_CAP,
                now,
            )
            .map_err(|_| DB)?
        {
            return Err(Failure::Refused("review_cap"));
        }
        let row = tx
            .query_row(
                "INSERT INTO bot_publishes (key,organization,project,item,action,target,state,sha,created_ms)
            VALUES (?1,?2,?3,?4,'review',?5,'intent',?6,?7)
            RETURNING key,item,action,target,state,sha,number,url,created_ms,error",
                params![key, organization, project, item, target, sha, now],
                super::publish_ledger::read,
            )
            .map_err(|_| DB)?;
        tx.commit().map_err(|_| DB)?;
        Ok(row)
    }
}

pub struct ReviewPublisher<'a> {
    pub store: &'a BotStore,
    pub app: &'a AppClient,
    pub token: &'a Arc<Token>,
    pub organization: &'a str,
    pub project: &'a str,
    pub login: &'a str,
    pub repo: &'a Repo,
    pub number: u64,
    pub head_sha: &'a str,
    pub now: i64,
    pub gate: &'a dyn Fn() -> Result<(), Failure>,
}

fn github_failure(error: Error) -> Failure {
    match error {
        Error::Status(403) | Error::Forbidden => Failure::Refused("missing_permission"),
        _ => error.into(),
    }
}

impl ReviewPublisher<'_> {
    fn url(&self, id: u64) -> String {
        links::review_page(&self.repo.full(), self.number, id)
    }

    pub fn existing(&self) -> Result<Option<ResultRef>, Failure> {
        for page in 1..=REVIEW_PAGES {
            let path = repo_path(
                self.repo,
                &format!("/pulls/{}/reviews?per_page=100&page={page}", self.number),
            );
            let listed = self
                .app
                .request(self.token, "GET", &path, None)
                .map_err(github_failure)?;
            let rows = listed.as_array().map(Vec::as_slice).unwrap_or_default();
            let found = rows.iter().find(|r| {
                r["commit_id"] == self.head_sha
                    && r["user"]["login"]
                        .as_str()
                        .is_some_and(|l| l.eq_ignore_ascii_case(self.login))
            });
            if let Some(found) = found {
                return Ok(Some(self.result(found)));
            }
            if rows.len() < FULL_PAGE {
                return Ok(None);
            }
        }
        Ok(None)
    }

    fn result(&self, value: &Value) -> ResultRef {
        let id = value["id"].as_u64();
        ResultRef {
            number: id,
            url: value["html_url"]
                .as_str()
                .map(str::to_string)
                .or_else(|| id.map(|id| self.url(id))),
        }
    }

    pub fn post(&self, plan: &ReviewPlan) -> Result<Row, Failure> {
        check_text(&plan.body)?;
        check_text(&plan.flat)?;
        for comment in &plan.comments {
            check_text(&comment.body)?;
        }
        let unsafe_text = self.token.appears_in(&plan.body)
            || self.token.appears_in(&plan.flat)
            || plan.comments.iter().any(|c| self.token.appears_in(&c.body));
        if unsafe_text || plan.comments.len() > MAX_INLINE {
            return Err(Failure::Refused("unsafe_body"));
        }
        (self.gate)()?;
        let item = format!("{}#{}", self.repo.full().to_ascii_lowercase(), self.number);
        let key = format!("review:{item}:{}:review", self.head_sha);
        let recovered = self.existing()?;
        let target = links::pull_page(&self.repo.full(), self.number);
        let row = self
            .store
            .review_intent(self, &key, &item, &target, recovered.is_some())?;
        if row.state == "done" {
            return Ok(row);
        }
        let result = match recovered {
            Some(found) => Ok(found),
            None => (self.gate)().and_then(|()| self.write(plan)),
        };
        match result {
            Ok(found) => self
                .store
                .publish_finish(&row, self.now, "done", &found, None)
                .map_err(|_| DB),
            Err(error) => {
                self.store
                    .publish_finish(
                        &row,
                        self.now,
                        "failed",
                        &ResultRef::default(),
                        Some(error.reason()),
                    )
                    .map_err(|_| DB)?;
                Err(error)
            }
        }
    }

    fn write(&self, plan: &ReviewPlan) -> Result<ResultRef, Failure> {
        let comments: Vec<Value> = plan
            .comments
            .iter()
            .map(|c| json!({"path": c.path, "line": c.line, "side": "RIGHT", "body": c.body}))
            .collect();
        let body = json!({
            "commit_id": self.head_sha,
            "event": EVENT,
            "body": plan.body,
            "comments": comments,
        });
        let path = repo_path(self.repo, &format!("/pulls/{}/reviews", self.number));
        let value = match self.app.request(self.token, "POST", &path, Some(&body)) {
            Err(Error::Status(422)) if !plan.comments.is_empty() => {
                (self.gate)()?;
                let flat = json!({
                    "commit_id": self.head_sha,
                    "event": EVENT,
                    "body": plan.flat,
                    "comments": [],
                });
                self.app.request(self.token, "POST", &path, Some(&flat))
            }
            other => other,
        }
        .map_err(github_failure)?;
        let found = self.result(&value);
        if found.number.is_none() {
            return Err(Failure::Failed("review_response"));
        }
        Ok(found)
    }
}

#[cfg(test)]
#[path = "review_post_tests.rs"]
mod tests;
