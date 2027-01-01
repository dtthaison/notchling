use super::*;
use crate::delegate::addresses::Keys;
use crate::delegate::choice::learn::{Learned, Special};
use crate::delegate::choice::{Closed, Why, Window};
use crate::delegate::quota::{pool_matches, pool_name, Quota, MAX_AGE_SECS};
use crate::delegate::target;
use crate::words::delegate as words;

const REVIEWER: Tool = Tool::Claude;
const SESSION_LABEL: &str = "5h";
const WEEK_LABEL: &str = "Week";

pub(super) struct Table {
    pub places: Vec<Place>,
    pub accounts: Vec<(Tool, Option<PoolAccount>)>,
    pub learned: Learned,
    pub running: u32,
    pub marked: bool,
    notes: Vec<(Tool, String, String)>,
    any_claude: Option<String>,
}

struct Settled {
    model: String,
    effort: String,
    note: Option<String>,
}

struct Step {
    tool: Tool,
    model: String,
    effort: String,
    stand_in: bool,
}

impl Step {
    fn of((tool, model, effort): (Tool, String, String), stand_in: bool) -> Step {
        Step {
            tool,
            model,
            effort,
            stand_in,
        }
    }
}

pub(in crate::delegate) fn chat_tool(deps: &Deps) -> Option<Tool> {
    deps.caller_tool.or_else(|| {
        target::TOOLS
            .iter()
            .find(|target| target.claims_account())
            .map(|target| target.tool())
    })
}

fn image_steps(deps: &Deps) -> Vec<(Tool, String, String)> {
    let Some(file) = deps.settings_file() else {
        return Vec::new();
    };
    let profile = Profile::load(&file);
    target::TOOLS
        .iter()
        .filter(|target| target.makes_images() && profile.is_on(target.catalog_tool()))
        .filter_map(|target| {
            let cell = profile.cell(ProfileRole::Image, target.catalog_tool())?;
            Some((target.tool(), cell.model.unwrap_or_default(), cell.effort))
        })
        .collect()
}

fn steps_for(role: &str, roles: &Roles, deps: &Deps) -> Vec<Step> {
    let marked = |step| Step::of(step, false);
    let mut steps: Vec<Step> = profile_steps(role, deps).into_iter().map(marked).collect();
    for tool in [Tool::Codex, Tool::Agy] {
        for pick in roles.tool(catalog_name(tool)).picks_for(role) {
            let ladder = ladder_of(role, pick, tool, roles).into_iter().enumerate();
            steps.extend(ladder.map(|(at, step)| Step::of(step, at > 0)));
        }
    }
    if is_review(role) {
        let own = claude_reviews::marked(deps);
        steps.extend(
            claude_reviews::reviewers(role, deps)
                .into_iter()
                .map(|(model, effort)| {
                    let stand_in = own.as_ref() != Some(&model);
                    Step::of((REVIEWER, model, effort), stand_in)
                }),
        );
    }
    if role == IMAGE {
        steps.extend(image_steps(deps).into_iter().map(marked));
    }
    steps
}

fn settled(
    role: &str,
    step: Step,
    roles: &Roles,
    deps: &Deps,
    lives: &mut Lives,
) -> Option<Settled> {
    let (tool, marked, effort) = (step.tool, step.model, step.effort);
    if target::of(tool).claims_account() {
        return (!enabled_claude(deps).is_empty()).then_some(Settled {
            model: marked,
            effort,
            note: None,
        });
    }
    if marked.is_empty() || lives.as_marked {
        return Some(Settled {
            model: marked,
            effort,
            note: None,
        });
    }
    let live = lives.of(tool, deps);
    let tool_roles = roles.tool(catalog_name(tool));
    let (model, effort, note) = resolve(tool, &marked, &effort, role, tool_roles, live);
    let model = model.filter(|model| accepts(tool, model, &effort, live))?;
    Some(Settled {
        model,
        effort,
        note,
    })
}

fn from_file(quota: Option<&Quota>, tool: Tool, model: &str, now: f64) -> [Option<Window>; 2] {
    let Some(quota) = quota.filter(|quota| now - quota.fetched <= MAX_AGE_SECS) else {
        return [None, None];
    };
    let wanted = pool_name(tool, model);
    let ours = |name: &str| wanted.is_none_or(|wanted| pool_matches(wanted, name));
    let named = quota.pools.iter().any(|pool| ours(&pool.name));
    let highest = |label: &str| {
        quota
            .pools
            .iter()
            .filter(|pool| !named || ours(&pool.name))
            .flat_map(|pool| &pool.windows)
            .filter(|window| window.label == label)
            .max_by(|a, b| a.percent.total_cmp(&b.percent))
            .map(|window| Window {
                used: window.percent,
                resets_at: window.resets_at,
                worth: None,
            })
    };
    [highest(SESSION_LABEL), highest(WEEK_LABEL)]
}

fn closed_by(verdict: &Verdict) -> Option<Closed> {
    match verdict {
        Verdict::Room => None,
        Verdict::Out(out) => Some(Closed::Until(out.resets_at)),
        Verdict::SignedOut => Some(Closed::SignedOut),
    }
}

struct Building<'a> {
    role: &'a str,
    deps: &'a Deps,
    learned: &'a Learned,
    keys: &'a Keys,
    chat: Option<Tool>,
    now: f64,
}

impl Building<'_> {
    fn login(&self, tool: Tool, offer: &Offer, pool: &[PoolAccount]) -> Option<usize> {
        let active = pool.iter().position(|account| account.active)?;
        let model = target::spends(tool, &offer.model);
        let file = self.deps.quota.as_ref().and_then(|s| s.load(tool));
        let room = quota::verdict(file.as_ref(), tool, model, self.now) == Verdict::Room;
        let next = pool::next_login(tool, model, pool, room, self.now);
        let named = next.and_then(|id| pool.iter().position(|account| account.id == id));
        Some(named.unwrap_or(active))
    }

    fn of_tool(
        &self,
        tool: Tool,
        pool: &[PoolAccount],
        offers: &[Offer],
        hit: Option<&AccountQuota>,
    ) -> Vec<(Option<PoolAccount>, Place)> {
        let on = |account: Option<&PoolAccount>, offers: &[Offer]| -> Vec<_> {
            let places = match account {
                Some(own) => self.of_account(tool, own, offers),
                None => self.alone(tool, offers, hit),
            };
            let with = |place| (account.cloned(), place);
            places.into_iter().map(with).collect()
        };
        if pool.is_empty() {
            return on(None, offers);
        }
        if target::of(tool).takes_account() {
            return pool.iter().flat_map(|own| on(Some(own), offers)).collect();
        }
        let mut logins: Vec<(Option<usize>, Vec<Offer>)> = Vec::new();
        for offer in offers {
            let login = self.login(tool, offer, pool);
            match logins.iter_mut().find(|(at, _)| *at == login) {
                Some((_, own)) => own.push(offer.clone()),
                None => logins.push((login, vec![offer.clone()])),
            }
        }
        logins
            .iter()
            .flat_map(|(at, own)| on(at.and_then(|at| pool.get(at)), own))
            .collect()
    }

    fn abilities(tool: Tool) -> Vec<String> {
        let mut abilities = vec![WRITE.to_string()];
        if target::of(tool).makes_images() {
            abilities.push(IMAGE.to_string());
        }
        abilities
    }

    fn of_account(&self, tool: Tool, account: &PoolAccount, offers: &[Offer]) -> Vec<Place> {
        let file = self.deps.quota.as_ref().and_then(|s| s.load(tool));
        let mut places: Vec<Place> = Vec::new();
        for offer in offers {
            let model = target::spends(tool, &offer.model);
            let pool = account.pool_of(tool, model);
            if let Some(place) = places.iter_mut().find(|place| place.pool == pool) {
                place.offers.push(offer.clone());
                continue;
            }
            let verdict = quota::verdict(file.as_ref(), tool, model, self.now);
            let key = self.keys.of_account(tool.raw(), &account.id);
            let usual = self
                .learned
                .usual_on(self.role, &offer.model, (&key, &pool));
            let place = account.place(tool, offer.clone(), &usual, self.now);
            let of_file =
                closed_by(&verdict).filter(|_| account.active || file_stops_all(tool, &verdict));
            places.push(Place {
                main: self.chat == Some(tool) && (account.active || account.asking),
                abilities: Self::abilities(tool),
                closed: place.closed.or(of_file),
                key,
                ..place
            });
        }
        places
    }

    fn alone(&self, tool: Tool, offers: &[Offer], hit: Option<&AccountQuota>) -> Vec<Place> {
        let file = self.deps.quota.as_ref().and_then(|s| s.load(tool));
        let mut places: Vec<Place> = Vec::new();
        for offer in offers {
            let model = target::spends(tool, &offer.model);
            let pool = pool_name(tool, model).unwrap_or_default().to_string();
            if let Some(place) = places.iter_mut().find(|place| place.pool == pool) {
                place.offers.push(offer.clone());
                continue;
            }
            let verdict = hit
                .and_then(|hit| hit.blocked(tool, model, self.now))
                .map_or_else(
                    || quota::verdict(file.as_ref(), tool, model, self.now),
                    Verdict::Out,
                );
            let [session, week] = from_file(file.as_ref(), tool, model, self.now);
            places.push(Place {
                tool: tool.raw().to_string(),
                pool,
                main: self.chat == Some(tool),
                abilities: Self::abilities(tool),
                offers: vec![offer.clone()],
                session,
                week,
                closed: closed_by(&verdict),
                ..Place::default()
            });
        }
        places
    }
}

impl Table {
    pub(super) fn of(role: &str, roles: &Roles, deps: &Deps, lives: &mut Lives, now: f64) -> Table {
        Table::with(role, roles, deps, lives, now, None)
    }

    pub(super) fn with(
        role: &str,
        roles: &Roles,
        deps: &Deps,
        lives: &mut Lives,
        now: f64,
        claimed: Option<(Tool, &str, &str)>,
    ) -> Table {
        let mut asked: Vec<&str> = vec![role];
        asked.extend([REVIEW, IMAGE].into_iter().filter(|kind| *kind != role));
        let mut marked = false;
        let mut notes = Vec::new();
        let mut offers: Vec<(Tool, Vec<Offer>)> = Vec::new();
        for kind in asked {
            for step in steps_for(kind, roles, deps) {
                marked |= kind == role;
                let (tool, stand_in) = (step.tool, step.stand_in);
                if lives.off.contains(&tool) {
                    continue;
                }
                let Some(one) = settled(kind, step, roles, deps, lives) else {
                    continue;
                };
                if kind == role {
                    notes.extend(one.note.map(|note| (tool, one.model.clone(), note)));
                }
                add(&mut offers, tool, (one.model, one.effort), (kind, stand_in));
            }
        }
        if let Some((tool, model, kind)) = claimed {
            let own = (model.to_string(), String::new());
            add(&mut offers, tool, own, (kind, false));
        }
        let reviewers: Vec<String> = offers
            .iter()
            .flat_map(|(_, offers)| offers)
            .filter(|offer| offer.roles.iter().any(|role| role == REVIEW))
            .map(|offer| offer.model.clone())
            .collect();
        let data = deps.catalog_file.as_deref().and_then(Path::parent);
        let keys = data.map(Keys::with_emails).unwrap_or_default();
        let learned = log::learned(deps, &reviewers, &keys, now);
        let chat = chat_tool(deps);
        let building = Building {
            role,
            deps,
            learned: &learned,
            keys: &keys,
            chat,
            now,
        };
        let (mut places, mut accounts, mut running) = (Vec::new(), Vec::new(), 0);
        for (tool, offers) in &offers {
            let pool = lives.pool(*tool, deps).to_vec();
            running += pool.iter().map(|account| account.jobs).sum::<u32>();
            let hit = lives.quota(*tool, deps);
            for (account, place) in building.of_tool(*tool, &pool, offers, hit) {
                accounts.push((*tool, account));
                places.push(place);
            }
        }
        let kinds = [REVIEW, IMAGE].map(|kind| Special {
            role: kind.to_string(),
            needs: needs_of(kind),
            by_another: is_review(kind),
        });
        learned.fill(&mut places, &kinds, chat.map(Tool::raw), now);
        Table {
            places,
            accounts,
            learned,
            running,
            marked,
            notes,
            any_claude: any_claude(deps),
        }
    }

    pub(super) fn models_like(&self, author: &str) -> Vec<String> {
        let mut models: Vec<String> = Vec::new();
        for offer in self.places.iter().flat_map(|place| &place.offers) {
            if claude_reviews::wrote(author, &offer.model) && !models.contains(&offer.model) {
                models.push(offer.model.clone());
            }
        }
        models
    }

    pub(super) fn seat(&self, at: (usize, usize), why: Why, now: f64) -> Option<Seat> {
        self.seat_named(at, why, now, |account| account.label.clone())
    }

    fn seat_named(
        &self,
        (seat, offer): (usize, usize),
        why: Why,
        now: f64,
        name: impl Fn(&PoolAccount) -> String,
    ) -> Option<Seat> {
        let (tool, account) = &self.accounts[seat];
        let account = account.as_ref()?;
        let account = &PoolAccount {
            label: name(account),
            ..account.clone()
        };
        let model = target::spends(*tool, &self.places[seat].offers[offer].model);
        let usage = account.usage_text(*tool, model);
        Some(Seat {
            id: account.id.clone(),
            label: account.label.clone(),
            active: account.active,
            reason: words::choice_reason(&usage, &say::why(why, now)),
            skipped: Vec::new(),
        })
    }

    pub(super) fn pick(
        &self,
        found: &mut Found,
        (seat, offer): (usize, usize),
        why: Why,
        now: f64,
    ) {
        let shown = |account: &PoolAccount| say::shown_account(account).1;
        let chosen = self.seat_named((seat, offer), why, now, shown);
        let tool = &self.accounts[seat].0;
        let offer = &self.places[seat].offers[offer];
        let seat = chosen;
        if target::of(*tool).claims_account() && found.account.is_none() {
            found.account = seat
                .as_ref()
                .map(|seat| seat.id.clone())
                .or_else(|| self.any_claude.clone());
        }
        let pick = (
            tool.raw().to_string(),
            offer.model.clone(),
            offer.effort.clone(),
        );
        found.room.offer(pick.clone());
        found.picks.push(pick);
        found.seats.push(seat);
        found.notes.extend(
            self.notes
                .iter()
                .filter(|(of, model, _)| of == tool && *model == offer.model)
                .map(|(_, _, note)| note.clone()),
        );
    }
}

fn add(
    offers: &mut Vec<(Tool, Vec<Offer>)>,
    tool: Tool,
    (model, effort): (String, String),
    (role, stand_in): (&str, bool),
) {
    let at = offers.iter().position(|(own, _)| *own == tool);
    let at = at.unwrap_or_else(|| {
        offers.push((tool, Vec::new()));
        offers.len() - 1
    });
    let own = &mut offers[at].1;
    if let Some(offer) = own.iter_mut().find(|offer| offer.model == model) {
        if !offer.roles.iter().any(|had| had == role) {
            offer.roles.push(role.to_string());
            if stand_in {
                offer.stands_in.push(role.to_string());
            }
        } else if !stand_in && offer.stands_in.iter().any(|had| had == role) {
            offer.stands_in.retain(|had| had != role);
            if offer.roles.first().is_some_and(|first| first == role) {
                offer.effort = effort;
            }
        }
        return;
    }
    own.push(Offer {
        maker: target::maker_of(&model).unwrap_or(tool.raw()).to_string(),
        model,
        effort,
        roles: vec![role.to_string()],
        stands_in: stand_in.then(|| role.to_string()).into_iter().collect(),
    });
}

#[cfg(test)]
#[path = "role_models_choice_real_tests.rs"]
mod real_tests;
