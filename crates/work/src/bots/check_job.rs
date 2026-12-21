use notchling_engine::cluster::blob::safe_name;
use notchling_engine::control::plan::Command;

use super::proof::{CheckKind, CheckResult, CheckV1, ResultV1};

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

pub const RUNNER_REASONS: [&str; 4] = [
    "needs_network",
    "repro_unclear",
    "runner_error",
    "head_moved",
];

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

    #[test]
    fn checks_command_contains_only_the_fixed_words_and_validated_job() {
        let mut manifest = CheckV1 {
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
        };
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
