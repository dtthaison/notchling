use crate::install_ops::default_skills;
use notchling_engine::delegate::skill::SkillTool;
use notchling_engine::install::skills::{apply_skills_only, part_id, update_skills, Only};
use notchling_engine::install::{plan_skills, Action, SkillSpec, ToolRoots, Want};
use notchling_engine::vault::skill as vault_skill;
use std::path::{Path, PathBuf};

const SANDBOX_HEADING: &str = "\n## In Codex's sandbox";

const AGENT_NOTE: &str = "\n## In Notchling Agent\n\nRun the `notchling` commands with the Bash tool: the Notchling socket is open in its sandbox. A command that waits must fit in Bash's 10 minute limit; run a longer one in the background. When a command has no network, run it again with `network: true`: the socket is open there too. When a command says Notchling isn't running, run it again with `unsandboxed: true`; that asks the user.\n";

fn without_sandbox_section(text: &str) -> String {
    let Some(start) = text.find(SANDBOX_HEADING) else {
        return text.to_string();
    };
    let tail = &text[start + SANDBOX_HEADING.len()..];
    let end = tail
        .find("\n## ")
        .map_or(text.len(), |n| start + SANDBOX_HEADING.len() + n);
    format!("{}{}", &text[..start], &text[end..])
}

fn agent_text(text: &str) -> String {
    format!("{}\n{AGENT_NOTE}", without_sandbox_section(text).trim_end())
}

fn variant(spec: &SkillSpec) -> Option<SkillTool> {
    [SkillTool::Codex, SkillTool::Claude, SkillTool::Antigravity]
        .into_iter()
        .find(|tool| spec.tools.contains(tool))
}

fn vault_spec(binary: &str) -> SkillSpec {
    let binary = binary.to_string();
    let saved = vec!["run `secrets` to list them".to_string()];
    crate::skills_index::with_index(
        &binary.clone(),
        SkillSpec {
            name: vault_skill::NAME.to_string(),
            tools: vec![SkillTool::Codex],
            text: Box::new(move |_| {
                vault_skill::content(&binary, &saved, vault_skill::SkillTool::Codex)
            }),
        },
    )
}

pub fn agent_specs(binary: &Path, codex_home: &Path) -> Vec<SkillSpec> {
    let mut specs = default_skills(binary, codex_home);
    specs.push(vault_spec(&binary.to_string_lossy()));
    specs
        .into_iter()
        .filter_map(|spec| {
            let tool = variant(&spec)?;
            let name = spec.name.clone();
            Some(SkillSpec {
                name,
                tools: vec![SkillTool::Codex],
                text: Box::new(move |_| agent_text(&(spec.text)(tool))),
            })
        })
        .collect()
}

fn roots(home: &Path) -> ToolRoots {
    ToolRoots {
        claude: PathBuf::new(),
        codex: home.to_path_buf(),
        antigravity: PathBuf::new(),
    }
}

pub fn install(home: &Path, binary: &Path, codex_home: &Path) -> usize {
    if std::fs::create_dir_all(home).is_err() {
        return 0;
    }
    let specs = agent_specs(binary, codex_home);
    let roots = roots(home);
    let wants: Vec<(String, Want)> = specs
        .iter()
        .map(|spec| (spec.name.clone(), Want::Install))
        .collect();
    let only: Only = plan_skills(&roots, &specs, &wants)
        .into_iter()
        .filter(|plan| plan.action == Action::Write)
        .map(|plan| (part_id(plan.tool, &plan.name), None))
        .collect();
    let mut wrote = 0;
    if !only.is_empty() {
        wrote += apply_skills_only(&roots, &specs, &wants, Some(&only))
            .iter()
            .filter(|result| result.wrote)
            .count();
    }
    wrote
        + update_skills(&roots, &specs, &|_, _| false, &|| true)
            .iter()
            .filter(|result| result.wrote)
            .count()
}

pub fn for_args(args: &[String], default_home: &Path, layout_codex: &Path) {
    let env = notchling_agent::secrets::ProcessEnv;
    let Some(home) = notchling_agent::cli::skills_home(args, &env, default_home) else {
        return;
    };
    let Ok(binary) = std::env::current_exe().and_then(|path| path.canonicalize()) else {
        return;
    };
    install(&home, &binary, layout_codex);
}
