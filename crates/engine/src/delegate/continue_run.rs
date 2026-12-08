use super::options::{Options, Tool};
use super::outcome::Outcome;
use super::quota;

const SAID_CHARS: usize = 1500;

pub(super) fn resume(options: &Options, hit: &Outcome) -> Option<Options> {
    if options.tool == Tool::Claude {
        return None;
    }
    let session = hit.session.as_deref().filter(|s| !s.is_empty())?;
    let mut next = options.clone();
    next.session = Some(session.to_owned());
    next.prompt = notchling_locale::delegate::continue_resume().to_owned();
    Some(next)
}

pub(super) fn restart(options: &Options, hit: &Outcome) -> Options {
    let mut next = options.clone();
    next.session = None;
    next.prompt = restart_prompt(&options.prompt, &hit.reply);
    next
}

pub(super) fn restart_prompt(original: &str, said: &str) -> String {
    let mut prompt = format!(
        "{original}\n\n{}",
        notchling_locale::delegate::continue_restart()
    );
    let said = tail(said.trim(), SAID_CHARS);
    if !said.is_empty() {
        prompt.push_str("\n\n");
        prompt.push_str(&notchling_locale::delegate::continue_said(said));
    }
    prompt
}

pub(super) fn failed_to_resume(attempt: &Outcome) -> bool {
    !attempt.timed_out
        && attempt.reply.trim().is_empty()
        && attempt
            .error
            .as_deref()
            .is_some_and(|error| quota::detect(error).is_none())
}

fn tail(text: &str, max: usize) -> &str {
    let count = text.chars().count();
    if count <= max {
        return text;
    }
    let skip = text
        .char_indices()
        .nth(count - max)
        .map_or(0, |(index, _)| index);
    &text[skip..]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(tool: Tool) -> Options {
        Options {
            tool,
            prompt: "review".into(),
            model: None,
            effort: None,
            folder: "/tmp".into(),
            out: None,
            write: false,
            map: false,
            session: None,
            timeout: std::time::Duration::from_secs(60),
            commands: Vec::new(),
        }
    }

    #[test]
    fn resume_needs_a_session_and_not_claude() {
        let mut hit = Outcome::new(Tool::Codex);
        assert!(resume(&options(Tool::Codex), &hit).is_none());
        hit.session = Some("s1".into());
        let next = resume(&options(Tool::Codex), &hit).unwrap();
        assert_eq!(next.session.as_deref(), Some("s1"));
        assert!(next.prompt.contains("Continue the same task"));
        assert!(resume(&options(Tool::Claude), &hit).is_none());
    }

    #[test]
    fn restart_keeps_the_task_and_drops_the_session() {
        let mut first = options(Tool::Agy);
        first.session = Some("old".into());
        let mut hit = Outcome::new(Tool::Agy);
        hit.reply = "x".repeat(4000) + "END";
        let next = restart(&first, &hit);
        assert_eq!(next.session, None);
        assert!(next.prompt.starts_with("review\n\n"));
        assert!(next.prompt.contains("git status"));
        assert!(next.prompt.ends_with("END"));
        assert!(next.prompt.len() < 2200);
    }

    #[test]
    fn restart_prompt_without_a_reply_has_no_said_part() {
        let prompt = restart_prompt("task", "  ");
        assert!(!prompt.contains("said last"));
    }

    #[test]
    fn only_a_silent_non_limit_error_counts_as_failed_to_resume() {
        let mut o = Outcome::new(Tool::Codex);
        assert!(!failed_to_resume(&o));
        o.error = Some("no rollout found".into());
        assert!(failed_to_resume(&o));
        o.reply = "partial".into();
        assert!(!failed_to_resume(&o));
        o.reply.clear();
        o.timed_out = true;
        assert!(!failed_to_resume(&o));
        o.timed_out = false;
        o.error = Some("Out of credits".into());
        assert!(!failed_to_resume(&o));
    }
}
