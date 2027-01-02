use crate::bots_build_reads::recipe_fits;
use crate::work_ops::same_org;
use notchling_work::bots::templates::{self, level_allows, ITEM_STATE_PREFIX};
use notchling_work::bots::{grants, BotStore, State, StoreError, TriggerKind, WorkItem};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lack {
    SwitchOff,
    VaultOff,
    NotInstalled,
    Level,
    Paused,
    Powers,
    Trigger,
    Unread,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    Starts,
    Split,
    Waits(Vec<Lack>),
    Gone(u64),
    Stuck,
    NotYet,
    NoKey,
}

impl Next {
    pub fn name(&self) -> &'static str {
        match self {
            Next::Starts => "starts",
            Next::Split => "split",
            Next::Waits(_) => "waits",
            Next::Gone(_) => "gone",
            Next::Stuck => "stuck",
            Next::NotYet => "not-yet",
            Next::NoKey => "no-key",
        }
    }
}

pub fn after_allow(
    store: &BotStore,
    [bots_on, vault_on]: [bool; 2],
    item: &WorkItem,
    now: i64,
) -> Next {
    let mut lacks = Vec::new();
    lacks.extend((!bots_on).then_some(Lack::SwitchOff));
    lacks.extend((!vault_on).then_some(Lack::VaultOff));
    match builder_lacks(store, item, now) {
        Ok(found) => lacks.extend(found),
        Err(_) => lacks.push(Lack::Unread),
    }
    if lacks.is_empty() {
        Next::Starts
    } else {
        Next::Waits(lacks)
    }
}

fn builder_lacks(store: &BotStore, item: &WorkItem, now: i64) -> Result<Vec<Lack>, StoreError> {
    let bot = templates::builder().bot;
    let project = item.project.as_str();
    let installed = store
        .list_instances(Some(project), None)?
        .into_iter()
        .find(|i| i.bot == bot && same_org(&item.organization, &i.organization));
    let powers = store.grant_powers(bot, project, now)?;
    let may_build =
        powers.is_some_and(|p| grants::covers(&p.powers) && grants::runnable(&p.powers));
    let mut lacks = Vec::new();
    if let Some(builder) = &installed {
        let building = format!("{ITEM_STATE_PREFIX}{}", State::Building.as_text());
        let listens = store.list_triggers(bot, project)?.iter().any(|t| {
            let event = matches!(&t.kind, TriggerKind::Event { name } if *name == building);
            t.on && event && recipe_fits(&t.recipe, item.spec.as_deref())
        });
        let checks = [
            (
                Lack::Level,
                level_allows(bot, templates::builder().recipe, builder.level),
            ),
            (Lack::Paused, !store.paused(bot, project)?),
            (Lack::Powers, may_build),
            (Lack::Trigger, listens),
        ];
        lacks.extend(
            checks
                .iter()
                .filter(|(_, fine)| !fine)
                .map(|(lack, _)| *lack),
        );
    } else {
        lacks.push(Lack::NotInstalled);
        lacks.extend((!may_build).then_some(Lack::Powers));
    }
    Ok(lacks)
}
