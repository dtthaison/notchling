use super::PersonalOps;
use crate::bots_ops::{bad, refuse, text_of};
use crate::setup_cards::shown;
use notchling_engine::bots::personal::media::pages::{self, Pages};
use notchling_engine::bots::personal::media::publish::{
    self, save_target, saved_target, stage, Connector, LocalFolder, PublishError, Staged, Target,
    LOCAL_FOLDER,
};
use notchling_engine::consent::{BotChangeAction, State, BOT_CHANGE};
use notchling_local_api::{ops, ApiError, Caller, Tier};
use notchling_locale as t;
use serde_json::{json, Value};
use std::path::Path;

const REQUEST_USAGE: &str =
    "bots.page.publish.request takes {\"bot\": text, \"id\": page, \"to\": folder?}";
const PUBLISH_USAGE: &str =
    "bots.page.publish takes {\"bot\", \"organization\", \"id\", \"sha256\", \"to\", \"consentId\"}";

pub(super) fn publish_refused(e: &PublishError) -> ApiError {
    let text = match e {
        PublishError::Folder => t::bots::assistant_page_publish_bad_folder().to_string(),
        PublishError::Changed => t::bots::assistant_page_publish_changed().to_string(),
        PublishError::NoTarget => t::bots::assistant_page_publish_no_target().to_string(),
        PublishError::Page(p) => p.code().to_string(),
        PublishError::Io(m) => m.clone(),
    };
    bad(&text).with_reason(e.code())
}

fn without_card(args: &Value) -> Value {
    let mut out = args.clone();
    if let Some(map) = out.as_object_mut() {
        map.remove("consentId");
        map.remove("cardId");
    }
    out
}

pub(super) fn card_text(staged: &Staged, connector: &dyn Connector) -> String {
    let place = connector.place();
    let who = t::bots::assistant_page_publish_who_local();
    let preview = staged.preview();
    if connector.holds(&staged.name) {
        t::bots::assistant_page_publish_card_replace(&place, who, &staged.row.title, &preview)
    } else {
        t::bots::assistant_page_publish_card(&place, who, &staged.row.title, &preview)
    }
}

impl PersonalOps {
    pub(super) fn page_publish_request(
        &self,
        caller: &Caller,
        args: &Value,
    ) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let id = text_of(args, "id").ok_or_else(|| bad(REQUEST_USAGE))?;
        let dir = pages::pages_dir(&self.data, home.organization(), home.bot());
        let pages = Pages::open(dir.clone());
        let staged = stage(&pages, id).map_err(|e| publish_refused(&e))?;
        let folder = match text_of(args, "to") {
            Some(to) => to.to_string(),
            None => saved_target(&dir)
                .map(|t| t.folder)
                .ok_or_else(|| publish_refused(&PublishError::NoTarget))?,
        };
        let connector = LocalFolder::new(Path::new(&folder)).map_err(|e| publish_refused(&e))?;
        if caller.tier != Tier::App {
            self.switch.check()?;
        }
        let text = card_text(&staged, &connector);
        let apply = json!({"op": ops::BOTS_PAGE_PUBLISH, "args": {
            "bot": home.bot(), "organization": home.organization(), "id": staged.row.id,
            "sha256": staged.sha256, "to": connector.place()}});
        let card = self.card(
            caller,
            args,
            BotChangeAction::PagePublish,
            (home.organization(), home.bot()),
            apply.clone(),
            apply,
            &text,
        )?;
        Ok(
            json!({"applied": false, "to": connector.place(), "kind": connector.kind(),
            "card": shown(self.consent()?, &card)}),
        )
    }

    fn approved_card(&self, args: &Value) -> Result<(), ApiError> {
        let needs = || {
            refuse(
                t::bots::assistant_page_publish_needs_card(),
                "needs_consent",
            )
        };
        let id = text_of(args, "cardId").ok_or_else(needs)?;
        let row = self
            .consent()?
            .store()
            .get(id)
            .map_err(ApiError::internal)?
            .ok_or_else(needs)?;
        let action = row.change.get("action").cloned().unwrap_or(Value::Null);
        let apply = row
            .change
            .pointer("/apply/args")
            .cloned()
            .unwrap_or(Value::Null);
        if row.kind != BOT_CHANGE
            || row.state != State::Applying
            || action != json!(BotChangeAction::PagePublish)
            || apply != without_card(args)
        {
            return Err(needs());
        }
        Ok(())
    }

    pub(super) fn page_publish(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        if caller.tier != Tier::App {
            return Err(refuse(
                t::bots::assistant_page_publish_needs_card(),
                "app_only",
            ));
        }
        self.approved_card(args)?;
        let (home, _) = self.open(caller, args)?;
        let id = text_of(args, "id").ok_or_else(|| bad(PUBLISH_USAGE))?;
        let sha = text_of(args, "sha256").ok_or_else(|| bad(PUBLISH_USAGE))?;
        let to = text_of(args, "to").ok_or_else(|| bad(PUBLISH_USAGE))?;
        let dir = pages::pages_dir(&self.data, home.organization(), home.bot());
        let connector = LocalFolder::new(Path::new(to)).map_err(|e| publish_refused(&e))?;
        let mut pages = Pages::open(dir.clone());
        let row =
            publish::publish(&mut pages, id, sha, &connector).map_err(|e| publish_refused(&e))?;
        save_target(
            &dir,
            &Target {
                kind: LOCAL_FOLDER.into(),
                folder: connector.place(),
            },
        )
        .map_err(|e| publish_refused(&e))?;
        Ok(json!({"applied": true, "page": row, "link": row.published}))
    }
}
