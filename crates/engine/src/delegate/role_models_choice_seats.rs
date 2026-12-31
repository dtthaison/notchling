use super::*;
use crate::delegate::choice::learn::{Learned, Special};
use crate::delegate::choice::{Closed, Why, Window};
use crate::delegate::quota::{pool_matches, pool_name, Quota, MAX_AGE_SECS};
use crate::delegate::target;
use crate::words::delegate as words;

const MAIN_CHAT: Tool = Tool::Claude;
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

fn steps_for(role: &str, roles: &Roles, deps: &Deps) -> Vec<(Tool, String, String)> {
    let mut steps = profile_steps(role, deps);
    for tool in [Tool::Codex, Tool::Agy] {
        for pick in roles.tool(catalog_name(tool)).picks_for(role) {
            steps.extend(ladder_of(role, pick, tool, roles));
        }
    }
    if is_review(role) {
        steps.extend(
            claude_reviews::reviewers(role, deps)
                .into_iter()
                .map(|(model, effort)| (MAIN_CHAT, model, effort)),
        );
    }
    if role == IMAGE {
        steps.extend(image_steps(deps));
    }
    steps
}

fn settled(
    role: &str,
    (tool, marked, effort): (Tool, String, String),
    roles: &Roles,
    deps: &Deps,
    lives: &mut Lives,
) -> Option<Settled> {
    if target::of(tool).claims_account() {
        return (!enabled_claude(deps).is_empty()).then_some(Settled {
            model: marked,
            effort,
            note: None,
        });
    }
    if marked.is_empty() {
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
    now: f64,
}

impl Building<'_> {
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
            let pool = account.pool_of(tool, &offer.model);
            if let Some(place) = places.iter_mut().find(|place| place.pool == pool) {
                place.offers.push(offer.clone());
                continue;
            }
            let model = offer.model.as_str();
            let verdict = quota::verdict(file.as_ref(), tool, model, self.now);
            let usual = self.learned.usual(self.role, model);
            let place = account.place(tool, offer.clone(), &usual, self.now);
            let of_file =
                closed_by(&verdict).filter(|_| account.active || file_stops_all(tool, &verdict));
            places.push(Place {
                main: tool == MAIN_CHAT && (account.active || account.asking),
                abilities: Self::abilities(tool),
                closed: place.closed.or(of_file),
                ..place
            });
        }
        places
    }

    fn alone(&self, tool: Tool, offers: &[Offer], hit: Option<&AccountQuota>) -> Vec<Place> {
        let file = self.deps.quota.as_ref().and_then(|s| s.load(tool));
        let mut places: Vec<Place> = Vec::new();
        for offer in offers {
            let model = offer.model.as_str();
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
                main: tool == MAIN_CHAT,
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
        let mut asked: Vec<&str> = vec![role];
        asked.extend([REVIEW, IMAGE].into_iter().filter(|kind| *kind != role));
        let mut marked = false;
        let mut notes = Vec::new();
        let mut offers: Vec<(Tool, Vec<Offer>)> = Vec::new();
        for kind in asked {
            for step in steps_for(kind, roles, deps) {
                marked |= kind == role;
                let tool = step.0;
                if lives.off.contains(&tool) {
                    continue;
                }
                let Some(one) = settled(kind, step, roles, deps, lives) else {
                    continue;
                };
                if kind == role {
                    notes.extend(one.note.map(|note| (tool, one.model.clone(), note)));
                }
                add(&mut offers, tool, (one.model, one.effort), kind);
            }
        }
        let reviewers: Vec<String> = offers
            .iter()
            .flat_map(|(_, offers)| offers)
            .filter(|offer| offer.roles.iter().any(|role| role == REVIEW))
            .map(|offer| offer.model.clone())
            .collect();
        let learned = log::learned(deps, &reviewers, now);
        let building = Building {
            role,
            deps,
            learned: &learned,
            now,
        };
        let (mut places, mut accounts, mut running) = (Vec::new(), Vec::new(), 0);
        for (tool, offers) in &offers {
            let pool = lives.pool(*tool, deps).to_vec();
            if pool.is_empty() {
                let built = building.alone(*tool, offers, lives.quota(*tool, deps));
                accounts.extend(built.iter().map(|_| (*tool, None)));
                places.extend(built);
            }
            for account in &pool {
                running += account.jobs;
                let built = building.of_account(*tool, account, offers);
                accounts.extend(built.iter().map(|_| (*tool, Some(account.clone()))));
                places.extend(built);
            }
        }
        let kinds = [REVIEW, IMAGE].map(|kind| Special {
            role: kind.to_string(),
            needs: needs_of(kind),
        });
        learned.fill(&mut places, &kinds, Some(MAIN_CHAT.raw()));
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

    pub(super) fn pick(
        &self,
        found: &mut Found,
        (seat, offer): (usize, usize),
        why: Why,
        now: f64,
    ) {
        let (tool, account) = &self.accounts[seat];
        let offer = &self.places[seat].offers[offer];
        let why = say::why(why, now);
        let seat = account.as_ref().map(|account| Seat {
            id: account.id.clone(),
            label: account.label.clone(),
            active: account.active,
            reason: words::choice_reason(&account.usage_text(*tool, &offer.model), &why),
            skipped: Vec::new(),
        });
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
    role: &str,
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
        }
        return;
    }
    own.push(Offer {
        maker: target::maker_of(&model).unwrap_or(tool.raw()).to_string(),
        model,
        effort,
        roles: vec![role.to_string()],
    });
}
