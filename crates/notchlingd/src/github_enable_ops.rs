use super::VerifyOps;
use crate::bots_ops::{bad, refuse, store_error, text_of};
use crate::consent_ops::{options, retry_of, ConsentOps, Opening};
use crate::setup_cards::{dry_run, fact, session_of, shown};
use notchling_engine::bots::model::{Instance, Level};
use notchling_engine::bots::templates;
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::{BotChangeAction, BOT_CHANGE};
use notchling_engine::github::Repo;
use notchling_local_api::{ops, ApiError, Caller};
use serde_json::{json, Value};

const USAGE: &str = "github.enable takes {\"repo\": \"owner/name\", \"bot\": \"reviewer\"|\"verifier\", \"off\": bool?, \"reason\": text?, \"dryRun\": bool?}";
const APPLY_USAGE: &str =
    "github.enable.apply takes {\"project\": text, \"bot\": text, \"on\": bool, \"was\": text?}";
fn stale() -> ApiError {
    refuse(
        "The bot or its repository changed since this card was opened. Ask again.",
        "settings_changed",
    )
}

const BOTS: [&str; 2] = ["reviewer", "verifier"];

fn template_for(bot: &str) -> &'static str {
    if bot == "reviewer" {
        "review-only"
    } else {
        "maintainer"
    }
}

impl VerifyOps {
    pub fn bind_app(&self, app: std::sync::Arc<crate::github_app_ops::GithubAppOps>) {
        let _ = self.app.set(app);
    }

    fn project_of_repo(&self, caller: &Caller, repo: &Repo) -> Result<String, ApiError> {
        let store = &self.bots.store;
        let mut names: Vec<String> = store
            .list_instances(None, None)
            .map_err(store_error)?
            .into_iter()
            .map(|i| i.project)
            .collect();
        names.sort();
        names.dedup();
        names
            .into_iter()
            .filter(|name| self.bots.sees(caller, name).unwrap_or(false))
            .find(|name| {
                store
                    .project_repo(name)
                    .ok()
                    .flatten()
                    .is_some_and(|row| row.repo.eq_ignore_ascii_case(&repo.full()))
            })
            .ok_or_else(|| {
                bad("No project has that repository. Map it to a project first (notchling bot propose --repo).")
                    .with_reason("no_project")
            })
    }

    fn reach(&self, target: &EnableTarget) -> Result<(), ApiError> {
        let app = self
            .app
            .get()
            .ok_or_else(|| refuse("The GitHub App isn't set up.", "no_app"))?;
        app.reaches(&target.organization, &target.repo).map(|_| ())
    }

    fn bound(
        &self,
        project: &str,
        bot: &str,
        args: &Value,
    ) -> Result<(EnableTarget, Option<Instance>), ApiError> {
        let target = self.enable_target(project)?;
        let field = |key: &str| args.get(key).and_then(Value::as_str);
        if !(field("repo") == Some(target.repo.full().as_str())
            && field("root") == Some(target.root.as_str())
            && field("organization") == Some(target.organization.as_str())
            && field("appId") == target.app_id.as_deref())
        {
            return Err(stale());
        }
        let instance = self
            .bots
            .store
            .list_instances(Some(project), None)
            .map_err(store_error)?
            .into_iter()
            .find(|i| i.bot == bot);
        if instance.as_ref().map(|i| i.level.as_str()) != field("was") {
            return Err(stale());
        }
        Ok((target, instance))
    }

    fn enable_target(&self, project: &str) -> Result<EnableTarget, ApiError> {
        let app = self
            .app
            .get()
            .ok_or_else(|| refuse("The GitHub App isn't set up.", "no_app"))?;
        let store = &self.bots.store;
        let row = store
            .project_repo(project)
            .map_err(store_error)?
            .ok_or_else(|| bad("There is no such project.").with_reason("no_project"))?;
        let repo = Repo::parse(&row.repo).map_err(|_| {
            bad("That project's repository is not owner/name.").with_reason("bad_repo")
        })?;
        let organization = app.root_organization(std::path::Path::new(&row.root));
        let instances = store
            .list_instances(Some(project), None)
            .map_err(store_error)?;
        if instances.iter().any(|i| i.organization != organization) {
            return Err(refuse(
                "The project's bots and its folder belong to different organizations.",
                "org_mismatch",
            ));
        }
        Ok(EnableTarget {
            app_id: app.linked_app_id(&organization),
            repo,
            root: row.root,
            organization,
        })
    }

    pub(super) fn github_enable(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.bots.gate()?;
        let repo = text_of(args, "repo")
            .and_then(|r| Repo::parse(r).ok())
            .ok_or_else(|| bad(USAGE).with_reason("bad_repo"))?;
        let bot = text_of(args, "bot")
            .filter(|b| BOTS.contains(b))
            .ok_or_else(|| bad(USAGE).with_reason("bad_bot"))?;
        let on = !args.get("off").and_then(Value::as_bool).unwrap_or(false);
        if let Some(app) = self.app.get() {
            app.caller_organization(caller)?;
        }
        let project = self.project_of_repo(caller, &repo)?;
        self.enable_card(caller, args, &project, &repo, bot, on)
    }

    fn enable_card(
        &self,
        caller: &Caller,
        args: &Value,
        project: &str,
        repo: &Repo,
        bot: &str,
        on: bool,
    ) -> Result<Value, ApiError> {
        let project = project.to_string();
        let target = self.enable_target(&project)?;
        if !target.repo.full().eq_ignore_ascii_case(&repo.full()) {
            return Err(stale());
        }
        let store = &self.bots.store;
        let instance = store
            .list_instances(Some(&project), None)
            .map_err(store_error)?
            .into_iter()
            .find(|i| i.bot == bot);
        let level = instance.as_ref().map(|i| i.level);
        let now_on = level.is_some_and(|l| l != Level::Off);
        if on == now_on {
            return Ok(json!({"project": project, "repo": repo.full(), "bot": bot,
                "on": now_on, "applied": true, "changed": false, "free": true}));
        }
        let preview = dry_run(args);
        if on && !preview {
            self.reach(&target)?;
        }
        let was = level.map(|l| l.as_str());
        let mut apply_args = json!({"project": project, "bot": bot, "on": on, "was": was,
            "repo": target.repo.full(), "root": target.root,
            "organization": target.organization, "appId": target.app_id.as_deref()});
        if on && instance.is_none() {
            apply_args["template"] = json!(template_for(bot));
        }
        let action = if on {
            BotChangeAction::Enable
        } else {
            BotChangeAction::Disable
        };
        let consent = &self.bots.consent;
        let digest = sha256_hex(apply_args.to_string().as_bytes());
        let (reason, expires_in_ms, key) = options(args);
        let opening = Opening {
            kind: BOT_CHANGE,
            target: format!("github-enable:{project}:{bot}"),
            change: json!({"action": action,
                "apply": {"op": ops::GITHUB_ENABLE_APPLY, "args": apply_args}}),
            facts: json!([fact(
                action.line(),
                json!({"bot": bot, "project": project, "repo": repo.full()})
            )]),
            request: json!({"op": ops::GITHUB_ENABLE, "action": action, "digest": digest}),
            parts: None,
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if preview {
            let would = consent.would(&opening)?;
            return Ok(
                json!({"dryRun": true, "op": ops::GITHUB_ENABLE, "would": "ask",
                "reachChecked": false, "change": opening.change, "request": would,
                "error": null}),
            );
        }
        session_of(&consent.who(caller))?;
        let opened = consent.open(caller, opening)?;
        Ok(shown(consent, opened.row()))
    }

    pub(super) fn github_enable_apply(
        &self,
        caller: &Caller,
        args: &Value,
    ) -> Result<Value, ApiError> {
        ConsentOps::app_only(caller)?;
        self.bots.gate()?;
        let project = text_of(args, "project").ok_or_else(|| bad(APPLY_USAGE))?;
        let bot = text_of(args, "bot")
            .filter(|b| BOTS.contains(b))
            .ok_or_else(|| bad(APPLY_USAGE))?;
        let on = args
            .get("on")
            .and_then(Value::as_bool)
            .ok_or_else(|| bad(APPLY_USAGE))?;
        let (first, _) = self.bound(project, bot, args)?;
        if on {
            self.reach(&first)?;
        }
        let _hold = self.bots.hold();
        self.bots.gate()?;
        let (target, instance) = self.bound(project, bot, args)?;
        let store = &self.bots.store;
        match (on, instance) {
            (true, None) => {
                let template = text_of(args, "template").ok_or_else(|| bad(APPLY_USAGE))?;
                let mut install = json!({"template": template, "project": project,
                    "only": [bot], "organization": target.organization});
                if let Some(value) = args.get("cardId") {
                    install["cardId"] = value.clone();
                }
                self.bots.install_held(caller, &install)?;
            }
            (true, Some(found)) => {
                let level = templates::find(&found.template.id)
                    .map_or(Level::Active, |template| template.level);
                store
                    .set_level(Some(bot), project, level)
                    .map_err(store_error)?;
            }
            (false, _) => {
                store
                    .set_level(Some(bot), project, Level::Off)
                    .map_err(store_error)?;
            }
        }
        Ok(
            json!({"project": project, "repo": target.repo.full(), "bot": bot, "on": on,
            "applied": true}),
        )
    }
}

struct EnableTarget {
    repo: Repo,
    root: String,
    organization: String,
    app_id: Option<String>,
}

#[cfg(test)]
#[path = "github_enable_ops_tests.rs"]
mod tests;
