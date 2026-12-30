use super::agy_pick;
use super::deps::Deps;
use super::family::{self, Newest};
use super::options::Tool;
use super::pool::{self, PoolAccount, Seat};
use super::quota::{self, Verdict};
use super::quota_switch::AccountQuota;
use super::review_loop;
use super::switches;
use crate::catalog::roles::{covers, Pick, Roles, ToolRoles};
use crate::catalog::Tool as CatalogTool;
use crate::cost_profile::{Profile, Role as ProfileRole};
use crate::tools::codex::models;
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

#[path = "role_models_claude.rs"]
mod claude_reviews;
use claude_reviews::{claude_review, has_agent_pick, is_review, Reviewer};
#[path = "role_models_room.rs"]
pub mod room;

pub fn catalog_name(tool: Tool) -> &'static str {
    match tool {
        Tool::Codex => "codex",
        Tool::Agy => "antigravity",
        Tool::Claude => "claude",
    }
}

pub fn suffix(roles: &ToolRoles, model: &str) -> String {
    let mut text = String::new();
    let picks = roles.picks_of(model);
    for pick in &picks {
        text.push_str(&format!("  [{} at {}]", pick.roles.join(", "), pick.effort));
    }
    let not_for = roles.not_for(model);
    if !not_for.is_empty() {
        text.push_str(&format!("  [not for {}]", not_for.join(", ")));
    }
    if let Some(note) = picks
        .iter()
        .map(|p| p.note.as_str())
        .find(|n| !n.is_empty())
    {
        text.push_str(&format!("\n    use: {note}"));
    }
    text
}

pub fn effort_lines(roles: &ToolRoles) -> Vec<String> {
    roles
        .not_for_efforts()
        .into_iter()
        .map(|(matching, effort, roles)| {
            let of = matching.map(|m| format!("{m} at ")).unwrap_or_default();
            format!("  not for {}: {of}effort {effort}", roles.join(", "))
        })
        .collect()
}

pub fn json_fields(roles: &ToolRoles, model: &str, into: &mut Value) {
    let picks = roles.picks_of(model);
    if !picks.is_empty() {
        into["roles"] = picks
            .iter()
            .flat_map(|p| {
                p.roles
                    .iter()
                    .map(|r| json!({"role": r, "effort": p.effort}))
            })
            .collect();
        if let Some(note) = picks
            .iter()
            .map(|p| p.note.as_str())
            .find(|n| !n.is_empty())
        {
            into["use"] = note.into();
        }
    }
    let not_for = roles.not_for(model);
    if !not_for.is_empty() {
        into["notFor"] = not_for.into();
    }
}

pub fn efforts_json(roles: &ToolRoles) -> Value {
    roles
        .not_for_efforts()
        .into_iter()
        .map(|(matching, effort, roles)| {
            let mut v = json!({"effort": effort, "notFor": roles});
            if let Some(m) = matching {
                v["match"] = m.into();
            }
            v
        })
        .collect()
}

#[derive(Default)]
pub struct Live {
    pub models: Vec<String>,
    pub hints: Vec<(String, String)>,
    pub efforts: Vec<(String, Vec<String>)>,
}

impl Live {
    pub(super) fn codex(listed: Vec<models::Model>, hints: Vec<(String, String)>) -> Self {
        Self {
            models: listed.iter().map(|m| m.slug.clone()).collect(),
            efforts: listed.into_iter().map(|m| (m.slug, m.efforts)).collect(),
            hints,
        }
    }

    pub(crate) fn lists(&self, model: &str) -> bool {
        self.models
            .iter()
            .any(|x| x == model || agy_pick::is_single_level_of(x, model))
    }

    pub(crate) fn replacement_effort<'a>(
        &'a self,
        model: &str,
        effort: &'a str,
    ) -> Option<&'a str> {
        let levels = self.efforts.iter().find(|(id, _)| id == model);
        match levels {
            Some((_, offered)) => crate::cost_profile::resolve::supported_effort(effort, offered),
            None => Some(effort),
        }
    }
}

pub fn codex_hints(codex_home: &Path) -> Vec<(String, String)> {
    hints_in(&codex_home.join("models_cache.json"))
}

pub fn codex_hints_with(codex_home: &Path, snapshot: Option<&Path>) -> Vec<(String, String)> {
    hints_in(&models::source_file(codex_home, snapshot))
}

fn hints_in(path: &Path) -> Vec<(String, String)> {
    use std::io::Read;
    let Ok(file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let mut data = Vec::new();
    if file.take(4 * 1024 * 1024).read_to_end(&mut data).is_err() {
        return Vec::new();
    }
    hints_of(&data)
}

pub fn hints_of(data: &[u8]) -> Vec<(String, String)> {
    let Ok(root) = serde_json::from_slice::<Value>(data) else {
        return Vec::new();
    };
    let target = |u: &Value| match u {
        Value::String(s) => Some(s.clone()),
        Value::Object(o) => ["model", "id", "slug"]
            .iter()
            .find_map(|k| o.get(*k).and_then(Value::as_str).map(String::from)),
        _ => None,
    };
    root.get("models")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let slug = m.get("slug").and_then(Value::as_str)?;
            let to = target(m.get("upgrade")?).filter(|t| !t.is_empty() && t != slug)?;
            Some((slug.to_string(), to))
        })
        .collect()
}

fn live_of(tool: Tool, deps: &Deps) -> Live {
    match tool {
        Tool::Codex => {
            let snapshot = deps.codex_snapshot();
            Live::codex(
                models::load_with(&deps.codex_home, snapshot.as_deref()),
                codex_hints_with(&deps.codex_home, snapshot.as_deref()),
            )
        }
        Tool::Agy => {
            let listed = deps
                .agy_binary
                .as_deref()
                .and_then(|agy| (deps.capture)(Path::new(agy), &["models"]))
                .map(|l| agy_pick::models(&l))
                .unwrap_or_default();
            Live {
                models: listed.iter().map(|(m, _)| m.clone()).collect(),
                hints: Vec::new(),
                efforts: listed,
            }
        }
        Tool::Claude => Live::default(),
    }
}

pub fn resolve(
    tool: Tool,
    marked: &str,
    effort: &str,
    role: &str,
    roles: &ToolRoles,
    live: &Live,
) -> (Option<String>, String, Option<String>) {
    let here = |m: &str| live.lists(m);
    let excluded = |m: &str| roles.excluded(m, effort, role);
    let usable = |m: &str| here(m) && !excluded(m);
    let hint = live
        .hints
        .iter()
        .find(|(m, _)| m == marked)
        .map(|(_, to)| to.as_str())
        .filter(|to| usable(to));
    let present = here(marked);
    let replacement_effort = |id: &str| live.replacement_effort(id, effort);
    let family = family::newest(marked, &live.models, |id| {
        excluded(id) || replacement_effort(id).is_none_or(|level| roles.excluded(id, level, role))
    });
    if usable(marked) {
        if tool != Tool::Codex {
            let note = match (hint, family) {
                (Some(to), _) => Some(format!("{to} replaces {marked} (the provider's hint)")),
                (None, Newest::One(id, true)) => Some(format!("newer in family: {id}")),
                _ => None,
            };
            return (Some(marked.to_string()), effort.to_string(), note);
        }
        let kept = live
            .replacement_effort(marked, effort)
            .filter(|level| !roles.excluded(marked, level, role));
        let lowered = |level: &str| {
            (level != effort)
                .then(|| format!("{marked} does not list {effort}; using it at {level}"))
        };
        let join = |parts: [Option<String>; 2]| {
            let parts: Vec<String> = parts.into_iter().flatten().collect();
            Some(parts.join("; ")).filter(|n| !n.is_empty())
        };
        if let Some(level) = kept {
            let base = match (hint, &family) {
                (Some(to), _) => Some(format!("{to} replaces {marked} (the provider's hint)")),
                (None, Newest::One(id, true)) => Some(format!("newer in family: {id}")),
                _ => None,
            };
            return (
                Some(marked.to_string()),
                level.to_string(),
                join([lowered(level), base]),
            );
        }
        if let Newest::One(id, newer) = family {
            let level = replacement_effort(id).unwrap_or(effort);
            return (
                Some(id.to_string()),
                level.to_string(),
                Some(format!(
                    "{marked} does not list {effort}; using {id} at {level} (same family{})",
                    if newer { ", newer" } else { "" }
                )),
            );
        }
        let lowest = live
            .efforts
            .iter()
            .find(|(id, _)| id == marked)
            .and_then(|(_, offered)| crate::cost_profile::resolve::lowest_effort(offered))
            .filter(|level| !roles.excluded(marked, level, role));
        if let Some(level) = lowest {
            return (
                Some(marked.to_string()),
                level.to_string(),
                Some(format!(
                    "{marked} lists no {effort} or lower; using its lowest, {level}"
                )),
            );
        }
    }
    let at = |level: &str| {
        if level == effort {
            String::new()
        } else {
            format!(" at {level}")
        }
    };
    let why = |newer: bool| {
        if present {
            format!("is not for {role}")
        } else if newer || hint.is_some() {
            "is gone".to_string()
        } else if tool == Tool::Codex {
            "is not listed by this Codex yet".to_string()
        } else {
            "is not listed yet".to_string()
        }
    };
    if let Some((to, level)) = hint.and_then(|to| {
        replacement_effort(to)
            .filter(|level| !roles.excluded(to, level, role))
            .map(|level| (to, level))
    }) {
        return (
            Some(to.to_string()),
            level.to_string(),
            Some(format!(
                "{marked} {}; using {to}{} (the provider's replacement)",
                why(true),
                at(level)
            )),
        );
    }
    match family {
        Newest::One(id, newer) => {
            let level = replacement_effort(id).unwrap_or(effort);
            (
                Some(id.to_string()),
                level.to_string(),
                Some(format!(
                    "{marked} {}; using {id}{} (same family{})",
                    why(newer),
                    at(level),
                    if newer { ", newer" } else { "" }
                )),
            )
        }
        Newest::Nothing => (None, effort.to_string(), None),
    }
}

pub struct Found {
    pub picks: Vec<(String, String, String)>,
    pub seats: Vec<Option<Seat>>,
    pub account: Option<String>,
    pub notes: Vec<String>,
    pub error: Option<String>,
    pub endpoint: Option<String>,
    room: room::Room,
}

fn agent_first(role: &str, deps: &Deps, found: &mut Found) -> Result<bool, String> {
    let Some(pick) = super::agent_roles::for_role(deps.catalog_file.as_deref(), role) else {
        return Ok(false);
    };
    let file = super::agent_target::endpoints_file(deps);
    if !super::agent_target::endpoint_known(file.as_deref(), &pick.endpoint) {
        return Err(crate::words::delegate::agent_endpoint_gone(&pick.endpoint));
    }
    found.picks.insert(
        0,
        (
            super::agent_target::AgentCli::NAME.to_string(),
            pick.model,
            pick.effort,
        ),
    );
    found.seats.insert(0, None);
    found.endpoint = Some(pick.endpoint);
    Ok(true)
}

fn endpoint_of<'a>(found: &'a Found, tool: &str) -> Option<&'a str> {
    (tool == super::agent_target::AgentCli::NAME)
        .then_some(found.endpoint.as_deref())
        .flatten()
}

struct Cand {
    tool: Tool,
    model: String,
    effort: String,
    note: Option<String>,
    verdict: Verdict,
    blocked_for_account: bool,
    stand_in: bool,
    seat: Option<Seat>,
}

fn family_of(model: &str) -> &str {
    model.split('-').next().unwrap_or(model)
}

#[derive(Default)]
struct Lives {
    codex: Option<Live>,
    agy: Option<Live>,
    claude: Option<Live>,
    quotas: Vec<(Tool, Option<AccountQuota>)>,
    pools: Vec<(Tool, Vec<PoolAccount>)>,
    off: Vec<Tool>,
}

impl Lives {
    fn of(&mut self, tool: Tool, deps: &Deps) -> &Live {
        let slot = match tool {
            Tool::Codex => &mut self.codex,
            Tool::Agy => &mut self.agy,
            Tool::Claude => &mut self.claude,
        };
        slot.get_or_insert_with(|| live_of(tool, deps))
    }

    fn quota(&mut self, tool: Tool, deps: &Deps) -> Option<&AccountQuota> {
        let at = self.quotas.iter().position(|(cached, _)| *cached == tool);
        let at = at.unwrap_or_else(|| {
            let snapshot = deps
                .quota_switch
                .as_ref()
                .and_then(|switch| switch.current(tool, Instant::now() + Duration::from_secs(1)));
            self.quotas.push((tool, snapshot));
            self.quotas.len() - 1
        });
        self.quotas[at].1.as_ref()
    }

    fn pool(&mut self, tool: Tool, deps: &Deps) -> &[PoolAccount] {
        let at = self.pools.iter().position(|(cached, _)| *cached == tool);
        let at = at.unwrap_or_else(|| {
            let accounts = deps.pool.as_ref().map_or_else(Vec::new, |pool| {
                pool.accounts(tool, Instant::now() + Duration::from_secs(1))
            });
            self.pools.push((tool, accounts));
            self.pools.len() - 1
        });
        &self.pools[at].1
    }
}

struct Taken {
    picks: Vec<(Tool, String, bool)>,
}

impl Taken {
    fn family_free(&self, c: &Cand) -> bool {
        !self
            .picks
            .iter()
            .any(|(_, m, _)| family_of(m) == family_of(&c.model))
    }

    fn holds(&self, tool: Tool, model: &str) -> bool {
        self.picks.iter().any(|(t, m, _)| *t == tool && m == model)
    }

    fn stands_in(&self, tool: Tool, model: &str) -> bool {
        self.picks
            .iter()
            .any(|(t, m, stand_in)| *stand_in && *t == tool && m == model)
    }

    fn model_free(&self, c: &Cand) -> bool {
        !self.holds(c.tool, &c.model)
    }
}

fn ladder_of(
    role: &str,
    head: &Pick,
    head_tool: Tool,
    roles: &Roles,
) -> Vec<(Tool, String, String)> {
    let mut steps = vec![(head_tool, head.model.clone(), head.effort.clone())];
    for tool in [Tool::Codex, Tool::Agy] {
        for p in roles.tool(catalog_name(tool)).users_picks_for(role) {
            let listed = steps.iter().any(|(t, m, _)| *t == tool && *m == p.model);
            if !listed {
                steps.push((tool, p.model.clone(), p.effort.clone()));
            }
        }
    }
    for s in head.ladder(role) {
        if let Some(tool) = Tool::from_name(&s.tool) {
            steps.push((tool, s.model.clone(), s.effort.clone()));
        }
    }
    let mut tools: Vec<Tool> = Vec::new();
    for (tool, _, _) in &steps {
        if [Tool::Codex, Tool::Agy].contains(tool) && !tools.contains(tool) {
            tools.push(*tool);
        }
    }
    for tool in tools {
        for p in &roles.tool(catalog_name(tool)).picks {
            let capable = p.roles.iter().any(|r| r != role && covers(r, role));
            let listed = steps.iter().any(|(t, m, _)| *t == tool && *m == p.model);
            if capable && !listed {
                steps.push((tool, p.model.clone(), p.effort.clone()));
            }
        }
    }
    steps
}

fn choose(
    role: &str,
    steps: Vec<(Tool, String, String)>,
    roles: &Roles,
    deps: &Deps,
    lives: &mut Lives,
    taken: &Taken,
) -> room::Chosen {
    let source = deps.quota.as_ref();
    let now = source.map_or_else(crate::transcript::util::now_secs, |s| s.now());
    let mut tried: Vec<Cand> = Vec::new();
    let mut own_held = false;
    for (at, (tool, marked, effort)) in steps.into_iter().enumerate() {
        if lives.off.contains(&tool) {
            continue;
        }
        let unlisted = ToolRoles::default();
        let named;
        let (tool_roles, live) = if tool == Tool::Claude {
            if enabled_claude(deps).is_empty() {
                continue;
            }
            named = Live {
                models: vec![marked.clone()],
                ..Live::default()
            };
            (&unlisted, &named)
        } else {
            (roles.tool(catalog_name(tool)), lives.of(tool, deps))
        };
        let (model, effort, note) = resolve(tool, &marked, &effort, role, tool_roles, live);
        let Some(model) = model else {
            continue;
        };
        if at == 0 && taken.stands_in(tool, &model) {
            return Err(None);
        }
        if at == 0 && taken.holds(tool, &model) {
            own_held = true;
            continue;
        }
        let stand_in = at > 0
            && tool_roles
                .users_picks_for(role)
                .iter()
                .any(|p| p.model == marked);
        if tool == Tool::Agy
            && (!agy_pick::accepted(&model, Some(&effort), &live.models)
                || !agy_pick::offers(&model, &effort, &live.efforts))
        {
            continue;
        }
        let quota = source.and_then(|s| s.load(tool));
        let account_hit = lives
            .quota(tool, deps)
            .and_then(|a| a.blocked(tool, &model, now));
        let mut blocked_for_account = account_hit.is_some();
        let file_verdict = quota::verdict(quota.as_ref(), tool, &model, now);
        let file_full = tool == Tool::Codex && matches!(file_verdict, Verdict::Out(_));
        let base = account_hit.map_or(file_verdict, Verdict::Out);
        let accounts = lives.pool(tool, deps);
        let (verdict, seat) = if accounts.is_empty() || file_full {
            (base, None)
        } else {
            let was_room = base == Verdict::Room;
            let (verdict, seat) = pool::settle(tool, &model, accounts, base, now);
            blocked_for_account |= was_room && matches!(verdict, Verdict::Out(_));
            (verdict, seat)
        };
        let cand = Cand {
            tool,
            model,
            effort,
            note,
            verdict,
            blocked_for_account,
            stand_in,
            seat,
        };
        if cand.verdict == Verdict::Room && taken.family_free(&cand) {
            return Ok(finish(tried, cand, now));
        }
        tried.push(cand);
    }
    let at = tried
        .iter()
        .position(|c| c.verdict == Verdict::Room && taken.model_free(c));
    match at {
        Some(i) => {
            let cand = tried.remove(i);
            tried.truncate(i);
            Ok(finish(tried, cand, now))
        }
        None if taken.picks.is_empty() && !tried.is_empty() => {
            let notes = skipped(&tried, now);
            let Some(first) = tried
                .into_iter()
                .find(|candidate| !candidate.blocked_for_account)
            else {
                return Err(Some(notes));
            };
            Ok((first, notes))
        }
        None if tried.is_empty() && !own_held => Err(None),
        None => Err(Some(skipped(&tried, now))),
    }
}

fn skipped(tried: &[Cand], now: f64) -> Vec<String> {
    tried
        .iter()
        .filter_map(|c| match &c.verdict {
            Verdict::Room => None,
            Verdict::Out(out) => Some(quota::note(&c.model, out, now)),
            Verdict::SignedOut => Some(format!("{}: {} is signed out", c.model, c.tool.raw())),
        })
        .collect()
}

fn finish(before: Vec<Cand>, chosen: Cand, now: f64) -> (Cand, Vec<String>) {
    let mut notes = skipped(&before, now);
    notes.extend(chosen.note.clone());
    if let Some(seat) = &chosen.seat {
        notes.extend(seat.skipped.iter().cloned());
    }
    (chosen, notes)
}

fn enabled_claude(deps: &Deps) -> Vec<String> {
    super::claude_account::enabled(deps.settings_file().as_deref())
}

fn any_claude(deps: &Deps) -> Option<String> {
    (!enabled_claude(deps).is_empty()).then(|| super::claude_account::AUTO.to_string())
}

fn profile_steps(role: &str, deps: &Deps) -> Vec<(Tool, String, String)> {
    let Some(picked) = ProfileRole::parse(role) else {
        return Vec::new();
    };
    if !matches!(
        picked,
        ProfileRole::Read
            | ProfileRole::Code
            | ProfileRole::Fix
            | ProfileRole::Judge
            | ProfileRole::Hardest
    ) {
        return Vec::new();
    }
    let Some(file) = deps.settings_file() else {
        return Vec::new();
    };
    let profile = Profile::load(&file);
    let mut steps = Vec::new();
    for (cat_tool, run_tool) in [
        (CatalogTool::Antigravity, Tool::Agy),
        (CatalogTool::Codex, Tool::Codex),
    ] {
        if !profile.is_on(cat_tool) {
            continue;
        }
        let Some(cell) = profile.cell(picked, cat_tool) else {
            continue;
        };
        let Some(model) = cell.model else {
            continue;
        };
        steps.push((run_tool, model, cell.effort));
    }
    if enabled_claude(deps).is_empty() || !profile.is_on(CatalogTool::Claude) {
        return steps;
    }
    if let Some(cell) = profile.cell(picked, CatalogTool::Claude) {
        if let Some(model) = cell.model {
            steps.push((Tool::Claude, model, cell.effort));
        }
    }
    steps
}

pub fn find(role: &str, roles: &Roles, deps: &Deps) -> Found {
    find_with(role, roles, deps, &[], None)
}

pub fn find_elsewhere(role: &str, roles: &Roles, deps: &Deps, away_from: Tool) -> Found {
    find_with(role, roles, deps, &[away_from], None)
}

pub(super) fn find_with(
    role: &str,
    roles: &Roles,
    deps: &Deps,
    away: &[Tool],
    listed_for: Option<&[String]>,
) -> Found {
    let role = role.to_lowercase();
    let mut found = Found {
        picks: Vec::new(),
        seats: Vec::new(),
        account: None,
        notes: Vec::new(),
        error: None,
        endpoint: None,
        room: room::Room::default(),
    };
    let mut marked = false;
    let mut seats = 0;
    let mut short = false;
    let mut usable = false;
    let mut lives = Lives {
        off: switches::off_tools(deps)
            .into_iter()
            .chain(away.iter().copied())
            .collect(),
        ..Lives::default()
    };
    let mut taken = Taken { picks: Vec::new() };
    let custom = profile_steps(&role, deps);
    if !custom.is_empty() {
        marked = true;
        seats = 1;
        let chosen = choose(&role, custom, roles, deps, &mut lives, &taken);
        if let Ok((cand, notes)) = found.room.note(chosen) {
            if cand.tool == Tool::Claude {
                found.account = cand
                    .seat
                    .as_ref()
                    .map(|seat| seat.id.clone())
                    .or_else(|| any_claude(deps));
            }
            found.seats.push(cand.seat);
            found
                .picks
                .push((cand.tool.raw().to_string(), cand.model, cand.effort));
            found.notes.extend(notes);
        }
    }
    if found.picks.is_empty() {
        for tool in [Tool::Codex, Tool::Agy] {
            let tool_roles = roles.tool(catalog_name(tool));
            let picks = tool_roles.picks_for(&role);
            if picks.is_empty() {
                continue;
            }
            marked = true;
            seats += picks.len();
            for pick in picks {
                let steps = ladder_of(&role, pick, tool, roles);
                let chosen = choose(&role, steps, roles, deps, &mut lives, &taken);
                let (cand, notes) = match found.room.note(chosen) {
                    Ok(chosen) => chosen,
                    Err(Some(notes)) if !found.picks.is_empty() => {
                        short = true;
                        found.notes.extend(notes);
                        continue;
                    }
                    Err(_) => continue,
                };
                usable |= cand.verdict == Verdict::Room;
                taken
                    .picks
                    .push((cand.tool, cand.model.clone(), cand.stand_in));
                let one = (cand.tool.raw().to_string(), cand.model, cand.effort);
                if !found.picks.contains(&one) {
                    if cand.tool == Tool::Claude && found.account.is_none() {
                        found.account = cand.seat.as_ref().map(|seat| seat.id.clone());
                    }
                    found.picks.push(one);
                    found.seats.push(cand.seat);
                }
                found.notes.extend(notes);
            }
        }
    }
    let (mut passed_over, mut why) = (Vec::new(), None);
    let stuck = marked && !usable && is_review(&role) && !has_agent_pick(&role, deps);
    if let Some(authors) = listed_for.filter(|_| stuck) {
        match claude_review(&role, roles, deps, &mut lives, authors) {
            Reviewer::Picked(cand, notes) => {
                found.account = cand
                    .seat
                    .as_ref()
                    .map(|seat| seat.id.clone())
                    .or_else(|| any_claude(deps));
                found.picks = vec![(cand.tool.raw().to_string(), cand.model, cand.effort)];
                found.seats = vec![cand.seat];
                found.notes.extend(notes);
            }
            Reviewer::Passed(notes, reason) => (passed_over, why) = (notes, reason),
        }
    }
    let agent = if listed_for.is_some() {
        agent_first(&role, deps, &mut found)
    } else {
        Ok(false)
    };
    if agent == Ok(true) {
        marked = true;
    }
    if seats >= 2 && short && found.picks.len() == 1 {
        found.notes.push(format!(
            "no second model for {role}: no other model for it has room"
        ));
    }
    if !marked {
        let known = roles.all_roles().join(", ");
        found.error = Some(format!(
            "no model marked for {role}; run delegate-models (roles in the catalog: {known})"
        ));
    } else if found.picks.is_empty() {
        found.notes = passed_over;
        let mut error = format!("no model for {role}; run delegate-models");
        if let Some(why) = why {
            error.push_str(". ");
            error.push_str(why);
        }
        found.error = Some(error);
    }
    found.notes.extend(
        lives
            .off
            .iter()
            .filter(|tool| !away.contains(tool))
            .map(|tool| switches::note(*tool)),
    );
    if let Err(gone) = agent {
        found.notes.push(gone);
    }
    found
}

fn account_of<'a>(found: &'a Found, at: usize, tool: &str) -> Option<&'a str> {
    let seat = found
        .seats
        .get(at)
        .and_then(|seat| seat.as_ref())
        .map(|seat| seat.id.as_str());
    seat.or_else(|| {
        (tool == Tool::Claude.raw())
            .then_some(found.account.as_deref())
            .flatten()
    })
}

fn pick_line(tool: &str, model: &str, effort: &str, account: Option<&str>) -> String {
    let mut line = format!("{tool} --model {model}");
    if !effort.is_empty() {
        line.push_str(&format!(" --effort {effort}"));
    }
    if let (true, Some(account)) = (tool == Tool::Claude.raw(), account) {
        line.push_str(&format!(" --account {account}"));
    }
    line
}

pub fn models_for(
    role: &str,
    json: bool,
    roles: &Roles,
    deps: &Deps,
    authors: &[String],
    out: &mut dyn Write,
) -> i32 {
    let found = find_with(role, roles, deps, &[], Some(authors));
    let code = i32::from(found.error.is_some());
    if json {
        let mut v = json!({
            "role": role.to_lowercase(),
            "picks": found.picks.iter().enumerate().map(|(at, (tool, model, effort))| {
                let mut one = json!({"tool": tool, "model": model});
                if !effort.is_empty() {
                    one["effort"] = effort.clone().into();
                }
                if let Some(endpoint) = endpoint_of(&found, tool) {
                    one["endpoint"] = endpoint.into();
                }
                if let Some(account) = account_of(&found, at, tool) {
                    one["account"] = account.into();
                }
                if let Some(Some(seat)) = found.seats.get(at) {
                    one["accountLabel"] = seat.label.clone().into();
                    one["active"] = seat.active.into();
                    one["reason"] = seat.reason.clone().into();
                }
                one
            }).collect::<Vec<_>>(),
            "notes": found.notes,
        });
        if let Some(e) = &found.error {
            v["error"] = e.clone().into();
        }
        let _ = writeln!(
            out,
            "{}",
            serde_json::to_string_pretty(&v).unwrap_or_default()
        );
        return code;
    }
    if let Some(e) = found.error {
        let mut lines = vec![e];
        lines.extend(found.notes.iter().map(|n| format!("note: {n}")));
        let _ = writeln!(out, "{}", lines.join("\n"));
        return code;
    }
    let mut lines: Vec<String> = found
        .picks
        .iter()
        .enumerate()
        .map(
            |(at, (tool, model, effort))| match endpoint_of(&found, tool) {
                Some(endpoint) => pick_line(
                    &format!("{tool} --endpoint {endpoint}"),
                    model,
                    effort,
                    None,
                ),
                None => pick_line(tool, model, effort, account_of(&found, at, tool)),
            },
        )
        .collect();
    lines.extend(
        found
            .picks
            .iter()
            .zip(&found.seats)
            .filter_map(|((_, model, _), seat)| {
                Some(format!("note: {model}: {}", seat.as_ref()?.reason))
            }),
    );
    lines.extend(found.notes.iter().map(|n| format!("note: {n}")));
    let _ = writeln!(out, "{}", lines.join("\n"));
    code
}

pub fn wants_for(args: &[String]) -> bool {
    args.iter().any(|a| a == "--for" || a.starts_with("--for="))
}

pub fn run_for(args: &[String], json: bool, deps: &Deps, out: &mut dyn Write) -> i32 {
    let roles = Roles::load(deps.catalog_file.as_deref());
    let mut role: Option<String> = None;
    let mut json = json;
    let mut extra: Option<&String> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--for" {
            role = Some(it.next().cloned().unwrap_or_default());
        } else if let Some(r) = a.strip_prefix("--for=") {
            role = Some(r.to_string());
        } else if a == "--json" {
            json = true;
        } else {
            extra.get_or_insert(a);
        }
    }
    let role = role.map(|r| r.trim().to_string()).filter(|r| !r.is_empty());
    let Some(role) = role else {
        let _ = writeln!(out, "--for needs a role: {}", roles.all_roles().join(", "));
        return 2;
    };
    if let Some(extra) = extra {
        let _ = writeln!(out, "--for takes only a role, not {extra}");
        return 2;
    }
    let not_by = std::env::var(review_loop::NOT_BY_ENV).unwrap_or_default();
    let authors: Vec<String> = not_by
        .split(',')
        .filter(|author| !author.trim().is_empty())
        .map(str::to_string)
        .collect();
    models_for(&role, json, &roles, deps, &authors, out)
}

#[cfg(test)]
#[path = "role_models_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "role_models_quota_tests.rs"]
mod quota_tests;

#[cfg(test)]
#[path = "role_models_pool_tests.rs"]
mod pool_tests;

#[cfg(test)]
#[path = "role_models_review_tests.rs"]
mod review_tests;

#[cfg(test)]
#[path = "role_models_rule_tests.rs"]
mod rule_tests;

#[cfg(test)]
#[path = "role_models_fallback_tests.rs"]
mod fallback_tests;
