use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{App, Global};
use notchling_engine::app_update::{self, Button};
use notchling_engine::control::RealLauncher;
use notchling_engine::settings::Settings;
use notchling_local_api::ops;
use serde_json::json;

use super::shell::{self, AppActions};
use crate::acting::Request;
use crate::actions::Actions;
use crate::chat::data::DataRoot;
use crate::welcome::about::{build_id, current};
use crate::welcome::updates::{
    self, Attempt, CurlFetcher, FeedFetcher, Inputs, Outcome, KILL_SWITCH, SETTING_KEY, TICK_SECS,
};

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

#[derive(Default)]
struct Shown(Option<Button>);

impl Global for Shown {}

pub fn button(cx: &App) -> Button {
    cx.try_global::<Shown>()
        .and_then(|s| s.0.clone())
        .unwrap_or(Button::Hidden)
}

fn show(cx: &mut App, next: Button) {
    if button(cx) == next {
        return;
    }
    let ready = match &next {
        Button::Update { version } => Some(version.clone()),
        _ => None,
    };
    if ready.is_some() {
        introduce(cx);
    }
    cx.set_global(Shown(Some(next)));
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
    show(cx, busy);
    let request = Request {
        op: ops::UPDATE_INSTALL,
        args: json!({}),
    };
    cx.spawn(async move |cx| {
        let sent = cx
            .background_executor()
            .spawn(async move { actions.read(&request) })
            .await;
        if sent.is_err() {
            cx.update(|cx| show(cx, Button::Update { version })).ok();
        }
    })
    .detach();
}

fn wanted(file: &Path, outcome: Option<&Outcome>) -> bool {
    matches!(outcome, Some(Outcome::Available(_))) && download_on(file)
}

fn daemon_button(actions: Option<Arc<Actions>>, download: bool) -> Option<Button> {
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
    Some(app_update::button_of(&status))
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
                    let shown = daemon_button(actions, download);
                    (outcome, next, shown)
                })
                .await;
            last = next;
            if let Some(outcome) = outcome {
                if cx.update(|cx| publish(cx, &outcome)).is_err() {
                    return;
                }
            }
            if let Some(button) = shown {
                if cx.update(|cx| show(cx, button)).is_err() {
                    return;
                }
            }
            cx.background_executor()
                .timer(Duration::from_secs(TICK_SECS))
                .await;
        }
    })
    .detach();
}
