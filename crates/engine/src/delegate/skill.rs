pub const NAME: &str = "notchling-delegate";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillTool {
    Claude,
    Codex,
    Antigravity,
}

pub const TEMPLATE: &str = r#"---
name: notchling-delegate
description: Use to hand a job to another AI tool on this Mac and get its result back — generate an image (Codex or Antigravity), get a second-opinion code review from a different model (Antigravity CLI with Gemini, or Codex with GPT), or any task the user wants another agent to do — with a chosen model and effort. Runs through Notchling, waits for the other tool to finish, prints its reply and the files it made.
---

# Delegate to another agent

```sh
'{binary}' delegate <codex|agy> [--model <m>] [--effort <e>] [--folder <dir>] [--out <dir>] [--write] [--map] [--session <id>] [--timeout <s>] [--json] -- '<prompt>'
```

- `codex`: OpenAI Codex (GPT models). Its image tool makes images.
- `agy`: Antigravity CLI (Gemini, also Claude and GPT-OSS models). Its image subagent makes images. A job, `--write` too, can run on another saved Antigravity login without switching. A run without `--account` stays on the active login while it has room. With `delegate agy --account <id|auto>`, `auto` takes, of all the logins with room in the model's pool, the one whose week resets first (the active login wins only a tie), passes over one near its 5-hour limit, and moves to the next login with room when a run hits its limit. A named login that hits its limit exits 7 (`busy`); a login it can't use safely exits 4 (`refused`) with the reason.
- `claude`: Claude Code on another Claude account, for a job that should not use the account you run on: `delegate claude --account <id|auto> [--model <m>] [--effort <e>] [--write] -- '<prompt>'`. `auto` (the default) takes, of the accounts turned on for delegated work that have room, the one whose week resets first, and passes over one near its 5-hour limit. It takes the main login only when no other account has room, and your own only when no other, the main one included, has room. Only the user turns an account on (Settings → Delegation, Use for delegated work); a named account that is off exits 4 (`refused`) and `error.ask` says what to ask the user. Each job is written to Activity and the cost log under its account, and the Inbox shows one notice per account per day.
- `--reason <text>`: why this tool, account and model (the `reason` from `delegate-models --for`); it is stored on the job and printed in the result (`reason` with `--json`). `delegate claude --account auto` writes its own.
- `--model`, `--effort`: pick both. `'{binary}' delegate-models` lists each tool's models and efforts. For agy, each model offers its own efforts (`'{binary}' delegate-models agy` lists them; `xhigh` is accepted only where a model lists it, `max` is read as high), and `gemini-4-argon-high` is read as model plus effort. After a tool updates its models, `'{binary}' models update` refreshes Notchling's lists.
- `--folder`: the workspace the other agent works in (default: the current folder). Name it for a review.
- `--write`: let it change files in that folder. Without it, it only reads (Codex read-only sandbox; agy's permission requests are declined and listed). Use `--write` only when the job is to change files.
- `--out <dir>`: copy the images, videos or audio it generated there. Without it, they are listed where the tool saved them.
- `--map`: attach a task map to the prompt (feature-map rows and `file:line` hits for the names in it); see Delegating well.
- `--session <id>`: continue that session (the id is in the output), for a follow-up on the same job.
- Exit code 0 when it finished, 1 when it failed, 124 on timeout (default 1800 s). Nested delegation stops at two levels.
- With `--json`, a failure prints `{"error": {...}, "result": {...}}`: the job's own `reply`, `session` and `error` are in `result`.

## A Claude account for a job

`delegate-models --for <role>` names `claude --model <m> --effort <e> --account auto` only when a Claude pick is marked for the role and at least one account is on for delegated work; with only one account on, the line names its id. Run that line as printed: `auto` chooses the account when the job starts. The `note:` line (with `--json`, `account` and `reason`) says which one it would take now. With no account on, `delegate claude` exits 4 and starts nothing; ask the user, never turn an account on yourself.

## A tool the user turned off

The user can turn a tool off for delegated work (Settings → Delegation: `delegateCodex`, `delegateAgy`, `delegateClaude`) to keep it free for their own work. Every session obeys it:

- `delegate <tool>` for an off tool exits 4 (`refused`) and starts nothing; `error.ask` names the setting and the command that asks the user to turn it back on.
- `delegate-models` and `delegate-models --for <role>` never list or pick an off tool and print a `note:` line (with `--json`, `"off": true` for the tool). Use the picks that remain, or do the job yourself.
- Read a switch with `'{binary}' settings get delegateCodex`. Turning one off needs no card; turning one on asks the user on a card in Notchling, so do it only when the user told you to, never to get around a refusal.
- An off switch never stops a job that is already running; it only refuses new ones.

It blocks until the other tool's turn ends; nothing polls. Run it in the background and carry on: {wait_note}

Output: a header line (tool, model, effort, time, tokens), `Session:`, `Generated:` and `Copied to:` file paths, any `Declined` permissions, then the other agent's reply. Read files it names before relying on them, and tell the user which tool and model did the work.

{own_choice}## Which model for a review

Pick it from Notchling, not from memory: `'{binary}' delegate-models --for <role>` prints the tool, model and effort to use, one line per pick (`codex --model <m> --effort <e>`), and a `note:` when the marked model is gone or a newer one exists in its family.

- `review`: after each task.
- `review-final`: the final review of a branch.
- `review-secrets`: code touching secrets, vault, auth or accounts. It prints two picks; run both.
- `spec-check`: a builder check of a spec.

`'{binary}' delegate-models` shows each model's roles and what it is not for (never review with those). If `--for` says no model is marked, run `delegate-models` and choose.

Before a long or paid job, check `'{binary}' limits --tool <tool>`: it exits 0 when the tool can run and 1 with the reason (`credits_out`, `pool_full`, `signed_out`, `stale`) when it can't. For Codex and agy it also lists every login of your organization with its last stored reading per pool (`accounts`), so a full pool on the login in use doesn't mean every login is full.

Use `--raw` with Claude to see the usage keys and percentages from its last reading.

- agy can't run commands in a review: put the diff and the task text in files under `.review/` and point it at them. Codex can run `git diff` itself.
- The output is another model's opinion: check each finding against the code before fixing it.

## Delegating well

When you delegate:

- One task per job, small enough for one run. Split big work into steps and run independent steps in parallel, each on its own branch.
- Hand over a map: the project's feature or area index if it has one, and the exact files and lines (`rg -n` of the names involved). `--map` builds this for you: it attaches the matching feature-map rows and `file:line` hits to the prompt and saves the map under `docs/local/` of the folder.
- A tool that can't run commands (agy) needs the code to change pasted into the prompt; `--map` inlines the lines around the top hits for it.
- Build and test after, yourself. Send failures back into the same session (`--session <id>`, or `delegate followup`) instead of starting a fresh job, so it keeps what it read.

When you are delegated to (Notchling adds this to the prompt of every job that may write files):

- Read the map first; read narrowly: search, then about 150 lines at a time.
- Where you may run commands, build and test only what you touched, each command under a time limit. A job that can't run commands (agy, claude without `--commands`) leaves building, testing and committing to the caller.
- Near the time or tool-call limit, commit what passes (where you may) and write a handoff: files, decisions, what the next step needs.

## Examples

```sh
'{binary}' limits --tool claude --raw
'{binary}' delegate codex --out ./assets -- 'Generate a 1024x1024 app icon: a paper plane, flat, blue on white.'
'{binary}' delegate agy --model <model> --effort high --folder . -- 'Review the uncommitted changes (git diff HEAD) for bugs. List each with file:line and why. Do not change files.'
'{binary}' delegate codex --model {codex_model} --effort high --write --folder ./site -- 'Add a dark mode to styles.css.'
```

Write the prompt so the other agent needs nothing from this conversation: the goal, the files, what to return. It sees the folder, not your context.
{tool_note}"#;

pub const OWN_CHOICE: &str = r#"## Which tool for a job

Don't choose the tool or the account yourself, and keep no order of tools: run `'{binary}' delegate-models --for <role>` right before each job and take the line it prints as it stands: its model, its effort and, where it has them, `--account`, `--for`, `--urgent` and `--waiting-since`. It knows the room every account has now.

- `--written-by <tool>[:<model>]`: who wrote the code a review is for, so another model reviews it. Give the model when you know it: with the tool alone, every model of that tool counts as the writer and reviews only when no other tool has room in time.
- `--urgent`: the job can't wait.
- `--waiting-since <time>`: the time the first refusal of this job named. Pass it with every later ask for the same job: five hours after it the job counts as urgent by itself.
- `--explain`: every candidate and why it was taken or not.
- No line and exit 1: nothing has room. When the text names a time (`tryAgainAt` with `--json`), ask again then, with the `--waiting-since` it names (`waitingSince` with `--json`), or do the job yourself.

"#;

impl SkillTool {
    pub fn wait_note(self) -> &'static str {
        match self {
            SkillTool::Claude => "with Bash `run_in_background: true` you are told when it exits, then read its output. In the foreground give it the longest timeout (600000 ms); an image takes about a minute, a review several.",
            SkillTool::Codex => "give it a long timeout; an image takes about a minute, a review several.",
            SkillTool::Antigravity => "give the terminal tool a long timeout; an image takes about a minute, a review several.",
        }
    }

    pub fn tool_note(self) -> &'static str {
        match self {
            SkillTool::Claude => "",
            SkillTool::Codex => "\n## In Codex's sandbox\n\nThe other tool needs the network and its own folders, so run `delegate` with escalated permissions (outside the sandbox) and give the user a one-line reason.\n",
            SkillTool::Antigravity => "\n## In Antigravity\n\nRun it through the terminal tool; with `--sandbox` ask the user to allow the command, since the other tool needs the network.\n",
        }
    }
}

pub fn content(binary: &str, tool: SkillTool, codex_model: Option<&str>) -> String {
    let own_choice = super::role_models::new_choice_is_on();
    content_with(binary, tool, codex_model, own_choice)
}

pub fn content_with(
    binary: &str,
    tool: SkillTool,
    codex_model: Option<&str>,
    own_choice: bool,
) -> String {
    TEMPLATE
        .replace("{own_choice}", if own_choice { OWN_CHOICE } else { "" })
        .replace("{wait_note}", tool.wait_note())
        .replace("{tool_note}", tool.tool_note())
        .replace("{codex_model}", codex_model.unwrap_or("<model>"))
        .replace("{binary}", binary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_skill_names_the_binary_and_the_tools_notes() {
        let claude = content("/Apps/N", SkillTool::Claude, None);
        assert!(claude.starts_with("---\nname: notchling-delegate\n"));
        assert!(claude.contains("'/Apps/N' delegate <codex|agy>"));
        assert!(claude.contains("'/Apps/N' delegate-models"));
        assert!(claude.contains("run_in_background"));
        assert!(claude.contains("'/Apps/N' models update"));
        assert!(!claude.contains("become high"));
        assert!(claude.contains("each model offers its own efforts"));
        assert!(claude.contains("delegate claude --account <id|auto>"));
        assert!(claude.contains("## A Claude account for a job"));
        assert!(claude.contains("--model <model> --effort high --write"));
        assert!(!claude.contains("escalated permissions"));
        assert!(claude.ends_with("not your context.\n"));
        assert!(
            content("/Apps/N", SkillTool::Codex, Some("gpt-x")).contains("escalated permissions")
        );
        assert!(content("/Apps/N", SkillTool::Codex, Some("gpt-x"))
            .contains("--model gpt-x --effort high --write"));
        assert!(content("/Apps/N", SkillTool::Antigravity, None).contains("## In Antigravity"));
    }

    #[test]
    fn no_placeholder_is_left_and_the_text_is_the_one_the_commands_accept() {
        for tool in [SkillTool::Claude, SkillTool::Codex, SkillTool::Antigravity] {
            let text = content("/b", tool, None);
            for left in ["{binary}", "{wait_note}", "{tool_note}", "{codex_model}"] {
                assert!(!text.contains(left), "{left}");
            }
        }
        for flag in [
            "--model",
            "--effort",
            "--folder",
            "--out",
            "--write",
            "--map",
            "--session",
            "--timeout",
            "--json",
        ] {
            assert!(TEMPLATE.contains(flag), "{flag}");
        }
        assert_eq!(NAME, "notchling-delegate");
    }

    #[test]
    fn the_skill_sends_the_model_choice_to_the_catalog() {
        let text = content("/Apps/N", SkillTool::Claude, None);
        assert!(text.contains("## Which model for a review"));
        assert!(text.contains("'/Apps/N' delegate-models --for <role>"));
        for role in crate::catalog::roles::Roles::built_in().all_roles() {
            assert!(text.contains(&format!("`{role}`")), "{role}");
        }
        for name in ["gpt-6", "astra", "hydrogen"] {
            assert!(
                !text.contains(name),
                "{name} is in the catalog, not the skill"
            );
        }
        assert!(text.contains(".review/"));
        assert!(text.contains("check each finding against the code"));
    }

    #[test]
    fn the_skill_leaves_the_choice_of_tool_and_account_to_delegate_models() {
        for tool in [SkillTool::Claude, SkillTool::Codex, SkillTool::Antigravity] {
            let text = content_with("/Apps/N", tool, None, true);
            assert!(!content("/Apps/N", tool, None).contains("--written-by"));
            assert!(text.contains("## Which tool for a job"));
            assert!(text.contains("take the line it prints"));
            for flag in [
                "--written-by <tool>[:<model>]",
                "--waiting-since <time>",
                "--urgent",
                "--explain",
            ] {
                assert!(text.contains(flag), "{flag}");
            }
        }
    }

    #[test]
    fn the_skill_says_how_to_delegate_and_how_to_work_when_delegated_to() {
        for tool in [SkillTool::Claude, SkillTool::Codex, SkillTool::Antigravity] {
            let text = content("/Apps/N", tool, None);
            assert!(text.contains("## Delegating well"));
            assert!(text.contains("One task per job"));
            assert!(text.contains("`--map` builds this for you"));
            assert!(text.contains("`--session <id>`, or `delegate followup`"));
            assert!(text.contains("When you are delegated to"));
            assert!(text.contains("search, then about 150 lines at a time"));
            assert!(text.contains("each command under a time limit"));
            assert!(text.contains("commit what passes (where you may) and write a handoff"));
        }
        assert!(
            content("/b", SkillTool::Claude, None).contains("[--write] [--map] [--session <id>]")
        );
        assert!(!TEMPLATE.contains("AGENTS.md"));
    }

    #[test]
    fn the_skill_says_what_an_off_tool_means() {
        let text = content("/Apps/N", SkillTool::Claude, None);
        assert!(text.contains("## A tool the user turned off"));
        assert!(text.contains("exits 4 (`refused`)"));
        assert!(text.contains("`'/Apps/N' settings get delegateCodex`"));
        assert!(text.contains("never stops a job that is already running"));
        for key in crate::settings::keys::DELEGATE_KEYS {
            assert!(text.contains(key), "{key}");
        }
    }

    #[test]
    fn it_matches_the_swift_text_apart_from_the_command_name() {
        assert!(TEMPLATE.contains("Exit code 0 when it finished, 1 when it failed, 124 on timeout (default 1800 s). Nested delegation stops at two levels."));
        assert!(TEMPLATE.contains("It sees the folder, not your context."));
    }
}
