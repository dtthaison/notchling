use super::{text_of, Class, Tool, ToolContext, ToolOutput};
use crate::provider::ToolSpec;
use crate::skills::{self, Skill};
use serde_json::{json, Value};

#[derive(Default)]
pub struct SkillTool {
    skills: Vec<Skill>,
}

impl SkillTool {
    pub fn new(skills: Vec<Skill>) -> SkillTool {
        SkillTool { skills }
    }

    fn find(&self, name: &str) -> Option<&Skill> {
        let name = name.trim();
        self.skills.iter().find(|s| s.name == name).or_else(|| {
            self.skills
                .iter()
                .find(|s| s.name.eq_ignore_ascii_case(name))
        })
    }
}

fn body_of(skill: &Skill) -> Result<String, String> {
    let real = skill
        .file
        .canonicalize()
        .map_err(|e| format!("Couldn't read the skill {}: {e}.", skill.name))?;
    if !real.starts_with(&skill.root) {
        return Err(format!(
            "The skill {} now points outside its folder; it was not loaded.",
            skill.name
        ));
    }
    let text =
        skills::read_limited(&real).map_err(|e| format!("The skill {}: {e}.", skill.name))?;
    Ok(skills::strip(&text).to_string())
}

impl Tool for SkillTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "Skill".into(),
            description: "Loads a listed skill's instructions by name. Use it when a skill fits the task, then follow it.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "name": {"type": "string", "description": "The skill's name."},
                    "args": {"type": ["string", "null"], "description": "Text to pass to the skill."}
                },
                "required": ["name", "args"],
                "additionalProperties": false
            }),
        }
    }

    fn class(&self) -> Class {
        Class::Free
    }

    fn read_only(&self) -> bool {
        true
    }

    fn detail(&self, input: &Value) -> String {
        text_of(input, "name").unwrap_or("").to_string()
    }

    fn run(&self, input: &Value, _ctx: &ToolContext) -> ToolOutput {
        let Some(name) = text_of(input, "name") else {
            return ToolOutput::error("Skill needs a name.");
        };
        let Some(skill) = self.find(name) else {
            let known: Vec<&str> = self.skills.iter().map(|s| s.name.as_str()).collect();
            return ToolOutput::error(&if known.is_empty() {
                format!("There is no skill named {name}; no skills are loaded.")
            } else {
                format!(
                    "There is no skill named {name}. Skills: {}.",
                    known.join(", ")
                )
            });
        };
        let body = match body_of(skill) {
            Ok(body) => body,
            Err(e) => return ToolOutput::error(&e),
        };
        let mut out = format!(
            "Skill {}\nFolder: {}\n\n{}",
            skill.name,
            skill.dir.display(),
            body.trim_end()
        );
        if let Some(args) = text_of(input, "args").filter(|a| !a.trim().is_empty()) {
            out.push_str(&format!("\n\nArguments: {}", args.trim()));
        }
        ToolOutput::ok(&out)
    }
}
