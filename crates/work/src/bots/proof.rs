use serde::{Deserialize, Serialize};

use super::machine::Detail;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckV1 {
    pub job: String,
    pub sha: String,
    pub base: String,
    pub kinds: Vec<CheckKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub test: Option<CheckTest>,
    pub timeout_s: u64,
    pub lock: CheckLock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckKind {
    ReproMain,
    ReproBranch,
    Full,
    Docs,
    Flutter,
    SelfTest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckTest {
    pub kind: TestKind,
    pub package: String,
    pub filter: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestKind {
    Cargo,
    Python,
    Flutter,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckLock {
    pub cargo: Option<String>,
    pub r#pub: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResultV1 {
    pub job: String,
    pub sha: String,
    pub steps: Vec<CheckStep>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repro: Option<Repro<CheckResult>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckStep {
    pub name: String,
    pub result: CheckResult,
    pub ms: u64,
    pub log: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub again: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excused: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<CheckPart>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckPart {
    pub crates: Vec<String>,
    #[serde(default)]
    pub wide: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub all: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckResult {
    Pass,
    Fail,
    Skip,
    Timeout,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repro<T> {
    pub main: T,
    pub branch: T,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressV1 {
    pub state: String,
    pub detail: Option<Detail>,
    pub attempt: u32,
    pub writer_runs: u32,
    pub step_ups: u32,
    pub fix_rounds: u32,
    pub review_rounds: u32,
    pub ci_rounds: u32,
    pub check_ms: u64,
    pub units: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pr: Option<PullRequest>,
    pub checks: CheckCounts,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parked_until: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub week_share: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequest {
    pub number: u64,
    pub url: String,
    pub draft: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckCounts {
    pub passed: u32,
    pub failed: u32,
    pub running: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProofV1 {
    pub item: String,
    pub issue: u64,
    pub spec: ProofSpec,
    pub base: String,
    pub head: String,
    pub commits: Vec<ProofCommit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repro: Option<Repro<ProofRepro>>,
    pub checks: Vec<ProofCheck>,
    pub zone: ProofZone,
    pub scope: ProofScope,
    pub review: ProofReview,
    pub writer: ProofWriter,
    pub cost: ProofCost,
    pub outputs: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProofSpec {
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProofCommit {
    pub sha: String,
    pub role: CommitRole,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitRole {
    Test,
    Fix,
    ReviewFix,
    CiFix,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProofRepro {
    pub sha: String,
    pub result: CheckResult,
    pub log: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProofCheck {
    pub kind: CheckKind,
    pub node: String,
    pub result: CheckResult,
    pub ms: u64,
    pub log: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub again: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excused: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<CheckPart>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProofZone {
    pub result: CheckResult,
    pub protected: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProofScope {
    pub files: u32,
    pub lines: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProofReview {
    #[serde(default)]
    pub head: String,
    pub model: String,
    pub verdict: ReviewVerdict,
    pub rounds: u32,
    pub findings: FindingCounts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewVerdict {
    Merge,
    Changes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindingCounts {
    pub must: u32,
    pub should: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProofWriter {
    pub tool: String,
    pub model: String,
    pub effort: String,
    pub runs: u32,
    pub step_up: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProofCost {
    pub units: f64,
    pub tokens: u64,
}

#[cfg(test)]
#[path = "proof_tests.rs"]
mod tests;
