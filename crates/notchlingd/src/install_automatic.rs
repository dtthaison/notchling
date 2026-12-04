use super::{InstallOps, InstallSetup};
use crate::inbox_ops::InboxOps;
use crate::{late_emit::Events, layout::Layout, switches::SwitchFlag, vault_ops::VaultOps};
use notchling_engine::inbox::{Item, Kind, State, INSTALL_AUTO_ID_PREFIX};
use notchling_engine::install::{
    self,
    hooks::{record_hook_marks, HookMarks},
    skills::{tool_name, update_skills},
    Want,
};
use notchling_engine::settings::{keys::SKILLS_AUTO_UPDATE, Settings};
use notchling_engine::tools::codex::models;
use notchling_engine::vault::random_id;
use notchling_locale as t;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::cell::OnceCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct History {
    build: Option<String>,
    hook_target: Option<PathBuf>,
    hooks: HookMarks,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum Updated {
    Skill { tool: &'static str, name: String },
    Hook { slot: String },
}

impl InstallOps {
    pub fn for_daemon(
        layout: &Layout,
        binary: Option<PathBuf>,
        switch: Arc<SwitchFlag>,
        events: Events,
        inbox: Arc<InboxOps>,
        vault: Arc<VaultOps>,
    ) -> Arc<Self> {
        let mut install = Self::new(InstallSetup::from_layout(layout, binary.clone()), switch)
            .with_events(events)
            .with_history(layout.state_dir().join("install-history.json"));
        if let Some(binary) = binary {
            install = install.with_skill(crate::vault_skill_wiring::spec(&binary, vault));
        }
        let install = Arc::new(install);
        install.update_on_start(layout.data_dir.join("settings.json"), inbox);
        install
    }

    pub fn with_history(mut self, path: PathBuf) -> Self {
        self.history = Some(path);
        self
    }

    fn history(&self) -> History {
        self.history
            .as_deref()
            .and_then(|path| {
                if !std::fs::symlink_metadata(path).ok()?.is_file() {
                    return None;
                }
                serde_json::from_slice(&std::fs::read(path).ok()?).ok()
            })
            .unwrap_or_default()
    }

    fn save_history(&self, history: &History) {
        if let Some(path) = &self.history {
            let saved = serde_json::to_vec(history).ok().is_some_and(|bytes| {
                notchling_platform::files::write_private_no_follow(path, &bytes).is_ok()
            });
            if !saved {
                eprintln!("{}", t::settings::skills_auto_update_history_failed());
            }
        }
    }

    pub(super) fn record_hooks(&self, text: &str, wanted: &install::Wanted) {
        if self.history.is_none()
            || [wanted.prompt, wanted.pages, wanted.fence, wanted.guard]
                .iter()
                .all(|want| *want == Want::Leave)
        {
            return;
        }
        let mut history = self.history();
        history.check_target(&self.setup.settings);
        record_hook_marks(text, wanted, &mut history.hooks, false);
        self.save_history(&history);
    }

    pub fn update_on_start(self: &Arc<Self>, settings: PathBuf, inbox: Arc<InboxOps>) {
        let install = Arc::downgrade(self);
        self.switch.subscribe(move |on| {
            if let (true, Some(install)) = (on, install.upgrade()) {
                install.auto_update(
                    &settings,
                    notchling_engine::cluster::build_id::build_id(),
                    &inbox,
                );
            }
        });
    }

    fn auto_update(&self, settings: &Path, build: Option<&str>, inbox: &InboxOps) {
        if !self.switch.is_on() {
            return;
        }
        self.auto_updated.get_or_init(|| {
            let _one_at_a_time = self.writing.lock().unwrap_or_else(|e| e.into_inner());
            let allowed = || {
                self.switch.is_on()
                    && Settings::open(settings)
                        .ok()
                        .and_then(|s| s.get_bool(SKILLS_AUTO_UPDATE))
                        == Some(true)
            };
            if !allowed() {
                return Vec::new();
            }
            let mut history = self.history();
            if build.is_some() && history.build.as_deref() == build {
                return Vec::new();
            }
            history.check_target(&self.setup.settings);
            let (mut updated, hook_failed) = self.auto_update_hooks(&mut history, &allowed);
            let model = OnceCell::new();
            let names = OnceCell::new();
            let swift = |name: &str, current: &str| {
                let model = || {
                    model
                        .get_or_init(|| {
                            models::load(&self.setup.tools.codex)
                                .into_iter()
                                .next()
                                .map(|m| m.slug)
                        })
                        .as_deref()
                        .unwrap_or("<model>")
                };
                let names = || {
                    names
                        .get_or_init(|| swift_vault_names(&settings.with_file_name("vault.json")))
                        .as_deref()
                };
                legacy_matches(self.setup.binary.as_deref(), name, current, model, names)
            };
            let skills = update_skills(&self.setup.tools, &self.setup.skills, &swift, &allowed);
            let failed = hook_failed || skills.iter().any(|result| result.error.is_some());
            updated.extend(
                skills
                    .into_iter()
                    .filter(|r| r.wrote)
                    .map(|r| Updated::Skill {
                        tool: tool_name(r.plan.tool),
                        name: r.plan.name,
                    }),
            );
            if !failed && allowed() {
                history.build = build.map(str::to_owned);
            }
            self.save_history(&history);
            if let Some(item) = notice(&updated, (self.clock)() as i64) {
                inbox.raise(item, None);
            }
            updated
        });
    }

    fn auto_update_hooks(
        &self,
        history: &mut History,
        allowed: &dyn Fn() -> bool,
    ) -> (Vec<Updated>, bool) {
        let Ok(request) = self.request(
            notchling_local_api::ops::INSTALL_PLAN,
            &json!({"what": [install::PROMPT_HOOKS, install::PAGE_HOOKS, install::GUARD_HOOKS]}),
        ) else {
            return (Vec::new(), false);
        };
        let Ok(wanted) = self.wanted(&request) else {
            return (Vec::new(), false);
        };
        match install::file::update_hooks(
            &self.setup.settings,
            &wanted,
            (self.clock)(),
            &history.hooks,
            allowed,
        ) {
            Ok(done) => {
                if done.wrote {
                    self.note_hook(super::Direction::Install, super::DoneOrFailed::Done);
                    for slot in &done.plan.hooks.updated {
                        history.hooks.remove(slot);
                    }
                }
                record_hook_marks(&done.plan.hooks.text, &wanted, &mut history.hooks, true);
                (
                    done.plan
                        .hooks
                        .updated
                        .into_iter()
                        .map(|slot| Updated::Hook { slot })
                        .collect(),
                    false,
                )
            }
            Err(install::FileError::NoFolder(_)) => (Vec::new(), false),
            Err(_) => (Vec::new(), true),
        }
    }
}

impl History {
    fn check_target(&mut self, path: &Path) {
        let target = std::fs::canonicalize(path).ok();
        if self.hook_target != target {
            self.hook_target = target;
            self.hooks.clear();
        }
    }
}

fn swift_vault_names(path: &Path) -> Option<Vec<String>> {
    let loaded = install::load(path).ok()?;
    if loaded.state == install::State::Missing {
        return Some(Vec::new());
    }
    let entries =
        serde_json::from_str::<Vec<notchling_engine::vault::VaultEntry>>(&loaded.text).ok()?;
    Some(notchling_engine::vault::skill::names(&entries))
}

fn legacy_matches<'a>(
    binary: Option<&Path>,
    name: &str,
    current: &str,
    model: impl FnOnce() -> &'a str,
    names: impl FnOnce() -> Option<&'a [String]>,
) -> bool {
    let template = match name {
        "notchling-delegate" => {
            include_str!("install_legacy/delegate.txt").replace("{model}", model())
        }
        "notchling-vault" => {
            let Some(names) = names() else {
                return false;
            };
            let saved = if names.is_empty() {
                "none yet".to_owned()
            } else {
                names.join(", ")
            };
            include_str!("install_legacy/vault.txt").replace("{saved}", &saved)
        }
        _ => return false,
    };
    const SWIFT_APP: &str = "/Applications/Notchling.app/Contents/MacOS/Notchling";
    current == template.replace("{binary}", SWIFT_APP)
        || binary
            .map(|bin| bin.with_file_name("Notchling"))
            .and_then(|bin| {
                bin.to_str()
                    .map(|bin| current == template.replace("{binary}", bin))
            })
            .unwrap_or(false)
}

fn notice(updated: &[Updated], now_ms: i64) -> Option<Item> {
    if updated.is_empty() {
        return None;
    }
    let detail = updated
        .iter()
        .map(|part| match part {
            Updated::Skill { tool, name } => {
                let tool = match *tool {
                    "claude" => t::settings::tool_claude_code(),
                    "codex" => t::settings::tool_codex(),
                    _ => t::settings::tool_antigravity(),
                };
                t::settings::skills_auto_update_notice_part(tool, name)
            }
            Updated::Hook { slot } => t::settings::skills_auto_update_notice_hook(slot),
        })
        .collect::<Vec<_>>()
        .join("\n");
    Some(Item {
        id: random_id(INSTALL_AUTO_ID_PREFIX)?,
        kind: Kind::Notice,
        title: t::settings::skills_auto_update_notice().to_owned(),
        detail,
        created_ms: now_ms,
        state: State::Open,
        ..Item::default()
    })
}

#[cfg(test)]
#[path = "install_automatic_tests.rs"]
mod tests;
