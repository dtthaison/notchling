use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use notchling_engine::bots::personal::actions::{family_of, Action, Verdict};
use notchling_engine::bots::personal::brain::Choice;
use serde_json::Value;

use crate::bots_personal_brain::{write_private, Run, ACTIVE_ACCOUNT, PROMPT_FILE};
use crate::bots_personal_ops::Judge;

pub const JUDGE_TIMEOUT_SECS: u64 = 120;
pub const JUDGE_ROLE: &str = "review";
pub const MAX_NOTES: usize = 5;
pub const MAX_NOTE_CHARS: usize = 300;

pub type Pool = Arc<dyn Fn() -> Vec<Choice> + Send + Sync>;

fn family(c: &Choice) -> Option<&'static str> {
    family_of(&c.model).or_else(|| family_of(&c.tool))
}

pub fn pick(writer: &str, pool: &[Choice]) -> Option<Choice> {
    let mine = family_of(writer)?;
    pool.iter()
        .find(|c| family(c).is_some_and(|f| f != mine))
        .cloned()
}

pub fn prompt_of(a: &Action) -> String {
    let payload = serde_json::to_string_pretty(&a.payload).unwrap_or_default();
    format!(
        "You check a draft that a personal assistant bot wrote while nobody was watching. \
         You only judge; you never send or change anything, and you use no tools.\n\n\
         Tool: {}\nClass: {}\nTarget: {}\nPlan: {}\n\nThe draft, as JSON:\n{}\n\n\
         List real problems only: a wrong or extra recipient, private facts that should not go out, \
         a claim the plan does not support, a tone that could hurt, a cost or deletion nobody asked for. \
         Answer with JSON only: {{\"issues\": <number of problems>, \"notes\": [<one short line per problem>]}}",
        a.tool,
        a.class.as_str(),
        a.target,
        a.plan,
        payload
    )
}

pub fn args_of(pick: &Choice, prompt: &Path, folder: &Path) -> Vec<String> {
    let mut args: Vec<String> = vec!["delegate".into(), pick.tool.clone()];
    let mut pair = |flag: &str, value: &str| {
        if !value.is_empty() {
            args.push(flag.into());
            args.push(value.into());
        }
    };
    pair("--model", &pick.model);
    pair("--effort", &pick.effort);
    pair("--folder", &folder.to_string_lossy());
    if pick.account != ACTIVE_ACCOUNT {
        pair("--account", &pick.account);
    }
    pair("--timeout", &JUDGE_TIMEOUT_SECS.to_string());
    pair(PROMPT_FILE, &prompt.to_string_lossy());
    args.push("--json".into());
    args
}

pub fn verdict_of(out: &str, pick: &Choice) -> Option<Verdict> {
    let v: Value = serde_json::from_str(out.trim()).ok()?;
    if v["ok"].as_bool() != Some(true) {
        return None;
    }
    let reply = v["reply"].as_str()?;
    let start = reply.find('{')?;
    let end = reply.rfind('}')?;
    let said: Value = serde_json::from_str(reply.get(start..=end)?).ok()?;
    let issues = u32::try_from(said["issues"].as_u64()?).ok()?;
    let notes = said["notes"]
        .as_array()
        .map(|n| {
            n.iter()
                .filter_map(Value::as_str)
                .take(MAX_NOTES)
                .map(|s| s.chars().take(MAX_NOTE_CHARS).collect())
                .collect()
        })
        .unwrap_or_default();
    Some(Verdict {
        judge: pick.model.clone(),
        family: family(pick)?.to_string(),
        issues,
        notes,
    })
}

pub fn delegate_judge(run: Run, pool: Pool, dir: PathBuf) -> Judge {
    let next = Arc::new(AtomicU64::new(0));
    Arc::new(move |a: &Action| {
        let choice = pick(&a.writer, &pool())?;
        std::fs::create_dir_all(&dir).ok()?;
        let n = next.fetch_add(1, Ordering::SeqCst);
        let file = dir.join(format!("judge-{}-{n}.txt", std::process::id()));
        let _ = std::fs::remove_file(&file);
        write_private(&file, &prompt_of(a)).ok()?;
        let out = run(&args_of(&choice, &file, &dir), &|_| {});
        let _ = std::fs::remove_file(&file);
        verdict_of(&out.ok()?, &choice)
    })
}

#[cfg(test)]
#[path = "bots_personal_judge_tests.rs"]
mod tests;
