use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{App, Global};
use notchling_engine::app_update::{self, Button};
use notchling_engine::control::RealLauncher;
use notchling_engine::settings::Settings;
use notchling_local_api::ops;
use notchling_locale as t;
use serde_json::json;

use super::shell::{self, AppActions};
use crate::acting::Request;
use crate::actions::Actions;
use crate::chat::data::DataRoot;
use crate::welcome::about::{build_id, current};
use crate::welcome::updates::{
    self, Attempt, CurlFetcher, FeedFetcher, Inputs, Outcome, KILL_SWITCH, SETTING_KEY, TICK_SECS,
};

const INSTALL_WATCH: Duration = Duration::from_secs(900);
const READY_TICK_SECS: u64 = 15;
const INSTALL_POLL: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Latest(Option<Outcome>);

impl Global for Latest {}

pub fn latest(cx: &App) -> Option<Outcome> {
    cx.try_global::<Latest>().and_then(|l| l.0.clone())
}

pub fn publish(cx: &mut App, outcome: &Outcome) {
    if latest(cx).as_ref() == Some(outcome) {
        return;
    }
    cx.set_global(Latest(Some(outcome.clone())));
    let version = match outcome {
        Outcome::Available(release) => Some(release.version.to_string()),
        _ => None,
    };
    shell::on_update(cx, version);
}

pub fn open_release_page(cx: &mut App) {
    if let Some(Outcome::Available(release)) = latest(cx) {
        cx.open_url(&release.page());
    }
}

fn setting_on(file: &Path) -> bool {
    Settings::open(file)
        .ok()
        .and_then(|s| s.get_bool(SETTING_KEY))
        .unwrap_or(true)
}

fn download_on(file: &Path) -> bool {
    Settings::open(file)
        .ok()
        .and_then(|s| s.get_bool(updates::DOWNLOAD_KEY))
        .unwrap_or(true)
}

#[derive(Default, PartialEq)]
struct Shown {
    button: Option<Button>,
    why: Option<String>,
    cuts: Cuts,
}

impl Global for Shown {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cuts {
    pub pauses: usize,
    pub shells: usize,
}

impl Cuts {
    pub fn of(status: &serde_json::Value) -> Cuts {
        let count = |key: &str| status["running"][key].as_array().map_or(0, Vec::len);
        Cuts {
            pauses: count("pauses"),
            shells: count("shells"),
        }
    }

    fn told(self, ready: String) -> String {
        let pauses = (self.pauses > 0).then(|| t::update::button_pauses(self.pauses as i64));
        let shells = (self.shells > 0).then(|| t::update::button_shells(self.shells as i64));
        let cut: Vec<String> = pauses.into_iter().chain(shells).collect();
        if cut.is_empty() {
            return ready;
        }
        format!("{ready}. {}.", cut.join(". "))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Look {
    Hidden,
    Dot { tip: String },
    Pill { label: String, tip: String },
}

pub fn look(button: &Button, failure: Option<&str>, cuts: Cuts) -> Look {
    match button {
        Button::Hidden => Look::Hidden,
        Button::Progress { version } => Look::Dot {
            tip: t::update::downloading_tip(version),
        },
        Button::Update { version } => Look::Pill {
            label: t::update::button().to_string(),
            tip: match failure {
                Some(why) => t::update::failed(why),
                None => cuts.told(t::update::button_tip(version)),
            },
        },
    }
}

pub fn button(cx: &App) -> Button {
    cx.try_global::<Shown>()
        .and_then(|s| s.button.clone())
        .unwrap_or(Button::Hidden)
}

pub fn failure(cx: &App) -> Option<String> {
    cx.try_global::<Shown>().and_then(|s| s.why.clone())
}

pub fn shown_look(cx: &App) -> Look {
    look(&button(cx), failure(cx).as_deref(), cuts(cx))
}

fn cuts(cx: &App) -> Cuts {
    cx.try_global::<Shown>()
        .map_or_else(Cuts::default, |s| s.cuts)
}

fn show(cx: &mut App, next: Button, why: Option<String>) {
    let cuts = cuts(cx);
    show_with(cx, next, why, cuts);
}

fn shown_of(button: Button, why: Option<String>, cuts: Cuts) -> Shown {
    let told = matches!(button, Button::Update { .. }) && why.is_none();
    Shown {
        cuts: if told { cuts } else { Cuts::default() },
        button: Some(button),
        why,
    }
}

fn kept_why(new: Option<String>, same_button: bool, old: Option<String>) -> Option<String> {
    new.or(old.filter(|_| same_button))
}

fn show_with(cx: &mut App, next: Button, why: Option<String>, cuts: Cuts) {
    let shown = shown_of(next.clone(), why, cuts);
    if cx.try_global::<Shown>() == Some(&shown) {
        return;
    }
    if button(cx) == next && failure(cx) == shown.why {
        cx.set_global(shown);
        cx.refresh_windows();
        return;
    }
    let ready = match &next {
        Button::Update { version } => Some(version.clone()),
        _ => None,
    };
    if ready.is_some() {
        introduce(cx);
    }
    cx.set_global(shown);
    shell::on_update_ready(cx, ready);
    cx.refresh_windows();
}

fn introduce(cx: &mut App) {
    let Some(actions) = cx.try_global::<AppActions>().map(|g| g.0.clone()) else {
        return;
    };
    let request = Request {
        op: ops::UPDATE_STATUS,
        args: json!({}),
    };
    cx.background_executor()
        .spawn(async move { actions.read(&request) })
        .detach();
}

pub fn install(cx: &mut App) {
    let Button::Update { version } = button(cx) else {
        return;
    };
    let Some(actions) = cx.try_global::<AppActions>().map(|g| g.0.clone()) else {
        return;
    };
    let busy = Button::Progress {
        version: version.clone(),
    };
    show(cx, busy, None);
    let request = Request {
        op: ops::UPDATE_INSTALL,
        args: json!({}),
    };
    cx.spawn(async move |cx| {
        let polling = actions.clone();
        let sent = cx
            .background_executor()
            .spawn(async move { actions.read(&request) })
            .await;
        if let Err(why) = sent {
            let back = Button::Update { version };
            cx.update(|cx| show(cx, back, Some(why))).ok();
            return;
        }
        let deadline = Instant::now() + INSTALL_WATCH;
        while Instant::now() < deadline {
            cx.background_executor().timer(INSTALL_POLL).await;
            let actions = Some(polling.clone());
            let state = cx
                .background_executor()
                .spawn(async move { daemon_state(actions, false) })
                .await;
            let Some(state) = state else {
                continue;
            };
            let settled = !matches!(state.button, Button::Progress { .. });
            if cx.update(|cx| state.show(cx)).is_err() || settled {
                return;
            }
        }
    })
    .detach();
}

fn wanted(file: &Path, outcome: Option<&Outcome>) -> bool {
    matches!(outcome, Some(Outcome::Available(_))) && download_on(file)
}

struct DaemonState {
    button: Button,
    why: Option<String>,
    cuts: Cuts,
}

impl DaemonState {
    fn show(self, cx: &mut App) {
        let same = button(cx) == self.button;
        let why = kept_why(self.why, same, failure(cx));
        show_with(cx, self.button, why, self.cuts);
    }

    fn tick(&self) -> u64 {
        match self.button {
            Button::Update { .. } => READY_TICK_SECS,
            _ => TICK_SECS,
        }
    }
}

fn daemon_state(actions: Option<Arc<Actions>>, download: bool) -> Option<DaemonState> {
    let actions = actions?;
    if download {
        let request = Request {
            op: ops::UPDATE_DOWNLOAD,
            args: json!({}),
        };
        let _ = actions.read(&request);
    }
    let request = Request {
        op: ops::UPDATE_STATUS,
        args: json!({}),
    };
    let status = actions.read(&request).ok()?;
    Some(DaemonState {
        button: app_update::button_of(&status),
        why: app_update::failure_of(&status),
        cuts: Cuts::of(&status),
    })
}

pub fn fetcher_for(root: &DataRoot) -> Arc<dyn FeedFetcher> {
    Arc::new(CurlFetcher::new(RealLauncher::new(&root.home)))
}

pub fn watch(cx: &mut App, root: &DataRoot) {
    let file = root.data_dir.join("settings.json");
    let fetcher = fetcher_for(root);
    let switch = std::env::var(KILL_SWITCH).ok();
    let started = Instant::now();
    cx.spawn(async move |cx| {
        let mut last: Option<Attempt> = None;
        loop {
            let (file, fetcher, switch) = (file.clone(), fetcher.clone(), switch.clone());
            let now = started.elapsed().as_secs();
            let found = cx.update(|cx| cx.try_global::<AppActions>().map(|g| g.0.clone()));
            let Ok(actions) = found else {
                return;
            };
            let (outcome, next, shown) = cx
                .background_executor()
                .spawn(async move {
                    let version = current().version;
                    let inputs = Inputs {
                        version: &version,
                        build: build_id(),
                        switch: switch.as_deref(),
                        setting: setting_on(&file),
                    };
                    let mut next = last;
                    let outcome = updates::tick(&mut next, now, &inputs, fetcher.as_ref());
                    let download = wanted(&file, outcome.as_ref());
                    let shown = daemon_state(actions, download);
                    (outcome, next, shown)
                })
                .await;
            last = next;
            if let Some(outcome) = outcome {
                if cx.update(|cx| publish(cx, &outcome)).is_err() {
                    return;
                }
            }
            let wait = shown.as_ref().map_or(TICK_SECS, DaemonState::tick);
            if let Some(state) = shown {
                if cx.update(|cx| state.show(cx)).is_err() {
                    return;
                }
            }
            cx.background_executor()
                .timer(Duration::from_secs(wait))
                .await;
        }
    })
    .detach();
}

#[cfg(test)]
#[path = "update_watch_tests.rs"]
mod tests;
