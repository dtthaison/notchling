use notchling_engine::control::plan::Command;
use notchling_engine::text::safe_name;

use super::proof::{CheckKind, CheckPart, CheckResult, CheckStep, CheckV1, ResultV1};

pub const DROP_ROOT: &str = "/Users/Shared/notchling-checks";
pub const RUNNER: &str = "/opt/notchling/runner/notchling-check";
pub const MAX_TIMEOUT_S: u64 = 3_600;
pub const MAX_FILE: u64 = 2 * 1024 * 1024;
pub const RESULT_FILE: &str = "result.json";
pub const MANIFEST_FILE: &str = "check.json";
pub const BUNDLE_FILE: &str = "code.bundle";
pub const MAX_FIRST_JOB: usize = 62;

pub fn hash(text: &str, length: usize) -> bool {
    text.len() == length
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn sha(text: &str) -> bool {
    hash(text, 40) || hash(text, 64)
}

pub fn out_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 80
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

impl CheckKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReproMain => "repro_main",
            Self::ReproBranch => "repro_branch",
            Self::Full => "full",
            Self::Docs => "docs",
            Self::Flutter => "flutter",
            Self::SelfTest => "self_test",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        serde_json::from_value(serde_json::Value::String(text.to_owned())).ok()
    }
}

fn test_part(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 240
        && value.as_bytes()[0].is_ascii_alphanumeric()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:/-".contains(&b))
}

impl CheckV1 {
    pub fn self_test(&self) -> bool {
        self.kinds == [CheckKind::SelfTest]
    }

    pub fn validate_first(&self) -> Result<(), &'static str> {
        if self.job.len() > MAX_FIRST_JOB {
            return Err("bad_manifest");
        }
        self.validate()
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if !safe_name(&self.job)
            || !sha(&self.sha)
            || !sha(&self.base)
            || self.sha.len() != self.base.len()
            || !(1..=MAX_TIMEOUT_S).contains(&self.timeout_s)
            || self.kinds.is_empty()
            || self.kinds.len() > 5
            || self
                .kinds
                .iter()
                .enumerate()
                .any(|(i, kind)| self.kinds[..i].contains(kind))
            || (self.kinds.contains(&CheckKind::SelfTest) && !self.self_test())
            || [self.lock.cargo.as_deref(), self.lock.r#pub.as_deref()]
                .into_iter()
                .flatten()
                .any(|lock| !hash(lock, 64))
        {
            return Err("bad_manifest");
        }
        let repro = self.kinds.contains(&CheckKind::ReproMain)
            || self.kinds.contains(&CheckKind::ReproBranch);
        if repro != self.test.is_some()
            || self
                .test
                .as_ref()
                .is_some_and(|t| !test_part(&t.package) || !test_part(&t.filter))
        {
            return Err("bad_test");
        }
        Ok(())
    }
}

pub fn runner_command(manifest: &CheckV1) -> Result<Command, &'static str> {
    manifest.validate()?;
    Ok(Command::new(&[
        "/usr/bin/sudo",
        "-n",
        "-u",
        "notchling-agent",
        RUNNER,
        &manifest.job,
    ]))
}

pub const NEEDS_NETWORK: &str = "needs_network";
pub const RUNNER_ERROR: &str = "runner_error";
pub const DISK_FULL: &str = "disk_full";
pub const WARM_DAMAGED: &str = "warm_damaged";
pub const RUNNER_REASONS: [&str; 6] = [
    NEEDS_NETWORK,
    "repro_unclear",
    RUNNER_ERROR,
    "head_moved",
    DISK_FULL,
    WARM_DAMAGED,
];

const MOST_EXCUSED: usize = 2_000;
const MOST_EXCUSED_BYTES: usize = 200_000;
const MOST_CRATES: usize = 400;

impl CheckStep {
    fn names_well(&self) -> bool {
        let named = |name: &String| {
            !name.is_empty()
                && name.len() <= 240
                && name
                    .chars()
                    .all(|c| c.is_alphanumeric() || "_:-".contains(c))
        };
        let lists = [&self.again, &self.excused, &self.missing];
        let short = |list: &Vec<String>| {
            list.len() <= MOST_EXCUSED
                && list.iter().map(String::len).sum::<usize>() <= MOST_EXCUSED_BYTES
        };
        lists.iter().all(|list| short(list))
            && lists.into_iter().flatten().all(named)
            && (self.excused.is_empty() || self.result == CheckResult::Pass)
    }
}

impl CheckPart {
    fn well(&self) -> bool {
        let named = |name: &String| {
            name.len() <= 64
                && name.starts_with(|c: char| c.is_ascii_alphanumeric())
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        };
        self.crates.len() <= MOST_CRATES && self.crates.iter().all(named)
    }
}

impl ResultV1 {
    pub fn validate_for(&self, manifest: &CheckV1) -> Result<(), &'static str> {
        if self.job != manifest.job
            || self.sha != manifest.sha
            || self.steps.is_empty()
            || self.steps.len() > manifest.kinds.len() + 1
            || self.steps.iter().enumerate().any(|(i, step)| {
                !out_name(&step.log)
                    || !step.log.ends_with(".log")
                    || step.ms > 86_400_000
                    || !step.names_well()
                    || !step.part.as_ref().is_none_or(CheckPart::well)
                    || self.steps[..i].iter().any(|s| s.name == step.name)
                    || (!manifest.kinds.iter().any(|kind| kind.as_str() == step.name)
                        && !RUNNER_REASONS.contains(&step.name.as_str()))
            })
        {
            return Err("bad_result");
        }
        let step = |kind: CheckKind| {
            self.steps
                .iter()
                .find(|s| s.name == kind.as_str())
                .map(|s| s.result)
        };
        let repro = (step(CheckKind::ReproMain), step(CheckKind::ReproBranch));
        if self.repro.as_ref().map(|r| (r.main, r.branch)) != repro.0.zip(repro.1) {
            return Err("bad_result");
        }
        if manifest.kinds.iter().any(|kind| step(*kind).is_none())
            && !self.steps.iter().any(|step| {
                RUNNER_REASONS.contains(&step.name.as_str()) || step.result == CheckResult::Timeout
            })
        {
            return Err("bad_result");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::proof::CheckLock;

    fn manifest() -> CheckV1 {
        CheckV1 {
            job: "check-123".into(),
            sha: "a".repeat(40),
            base: "b".repeat(40),
            kinds: vec![CheckKind::Full],
            test: None,
            timeout_s: 90,
            lock: CheckLock {
                cargo: None,
                r#pub: None,
            },
        }
    }

    #[test]
    fn excused_tests_need_a_pass_plain_names_and_a_short_list() {
        let valid_with = |again, result, excused, missing| {
            let step = CheckStep {
                again,
                name: "full".into(),
                result,
                ms: 1,
                log: "full.log".into(),
                excused,
                missing,
                part: None,
            };
            let result = ResultV1 {
                job: "check-123".into(),
                sha: "a".repeat(40),
                steps: vec![step],
                repro: None,
            };
            result.validate_for(&manifest()).is_ok()
        };
        let valid = |result: CheckResult, excused: Vec<String>, missing: Vec<String>| {
            valid_with(Vec::new(), result, excused, missing)
        };
        let one = |name: &str| vec![name.to_string()];
        let again = |name: &str, result| valid_with(one(name), result, Vec::new(), Vec::new());
        assert!(again("net::slow", CheckResult::Pass) && again("net::slow", CheckResult::Fail));
        assert!(!again("a b", CheckResult::Pass));
        assert!(valid(
            CheckResult::Pass,
            one("net::port"),
            one("cargo-deny")
        ));
        assert!(valid(CheckResult::Fail, Vec::new(), one("cargo-deny")));
        assert!(!valid(CheckResult::Fail, one("net::port"), Vec::new()));
        for odd in ["", "a b", "a`b", "@someone", "a\nb"] {
            assert!(!valid(CheckResult::Pass, one(odd), Vec::new()), "{odd:?}");
        }
        let many = |n: usize, name: &str| vec![name.to_string(); n];
        assert!(valid(CheckResult::Pass, many(2_000, "port"), Vec::new()));
        assert!(!valid(CheckResult::Pass, many(2_001, "port"), Vec::new()));
        let long = "p".repeat(200);
        assert!(valid(CheckResult::Pass, many(1_000, &long), Vec::new()));
        assert!(!valid(CheckResult::Pass, many(1_001, &long), Vec::new()));
    }

    #[test]
    fn the_part_of_the_tests_that_ran_holds_plain_crate_names_only() {
        let valid = |part: serde_json::Value| {
            let step = serde_json::json!({"name": "full", "result": "pass", "ms": 1,
                "log": "full.log", "part": part});
            let doc = serde_json::json!({"job": "check-123", "sha": "a".repeat(40),
                "steps": [step]});
            let result: ResultV1 = serde_json::from_value(doc).unwrap();
            assert!(result.steps[0].part.is_some());
            result.validate_for(&manifest()).is_ok()
        };
        let part = |crates: &[&str]| serde_json::json!({"crates": crates, "wide": true});
        assert!(valid(part(&["notchling-work", "notchlingd_bots"])));
        assert!(valid(part(&[])));
        for odd in ["", "a b", "a`b", "@someone", "-a", &"a".repeat(65)] {
            assert!(!valid(part(&[odd])), "{odd:?}");
        }
        assert!(valid(part(&["a"; 400])));
        assert!(!valid(part(&["a"; 401])));
    }

    #[test]
    fn checks_command_contains_only_the_fixed_words_and_validated_job() {
        let mut manifest = manifest();
        assert_eq!(
            runner_command(&manifest).unwrap().argv,
            [
                "/usr/bin/sudo",
                "-n",
                "-u",
                "notchling-agent",
                RUNNER,
                "check-123"
            ]
        );
        manifest.job = "../escape".into();
        assert!(runner_command(&manifest).is_err());
        assert!(out_name("cargo-test.log"));
        assert!(!out_name("out/cargo-test.log"));
    }
}
