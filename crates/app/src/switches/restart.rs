use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::feed::SwitchFeed;
use super::Switch;
use crate::acting::Acting;
use crate::actions::Actions;
use crate::chat::data::DataRoot;
use crate::phone::bridge::Bridge;
use crate::remembered::{Ask, Loaded, Memory, SwitchStore};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Area {
    Acting,
    Bridge,
    Accounts,
    Vault,
    Install,
    Machines,
    Bots,
}

impl Area {
    pub const ALL: [Area; 7] = [
        Area::Acting,
        Area::Bridge,
        Area::Accounts,
        Area::Vault,
        Area::Install,
        Area::Machines,
        Area::Bots,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Area::Acting => "Sessions",
            Area::Bridge => "Phone Bridge",
            Area::Accounts => "Logins",
            Area::Vault => "Vault",
            Area::Install => "Install",
            Area::Machines => "Machines",
            Area::Bots => "Bots",
        }
    }

    pub fn meaning(self) -> &'static str {
        match self {
            Area::Acting => "Sessions: this app replies, answers and acts on live sessions.",
            Area::Bridge => "Phone Bridge: paired phones can connect to this Mac.",
            Area::Accounts => {
                "Logins: this app switches accounts, manages lanes and watches limits."
            }
            Area::Vault => "Vault: agents can ask to use your saved secrets.",
            Area::Install => "Install: this app may write hooks and skills.",
            Area::Machines => "Machines: agents may ask to reach and change your machines.",
            Area::Bots => "Bots: maintainer bots may run and open pull requests.",
        }
    }

    pub fn named(name: &str) -> Option<Area> {
        match name {
            "acting" => Some(Area::Acting),
            "bridge" => Some(Area::Bridge),
            other => Switch::parse(other).map(Area::of),
        }
    }

    pub fn of(switch: Switch) -> Area {
        match switch {
            Switch::Accounts => Area::Accounts,
            Switch::Vault => Area::Vault,
            Switch::Install => Area::Install,
            Switch::Machines => Area::Machines,
            Switch::Bots => Area::Bots,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    Detached,
    On,
    Off,
}

impl Said {
    pub fn from_bool(on: bool) -> Said {
        if on {
            Said::On
        } else {
            Said::Off
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirm {
    pub title: &'static str,
    pub lines: Vec<String>,
    pub ok: &'static str,
    pub areas: Vec<Area>,
}

pub const NOTICE_SIZE: (f32, f32) = (460.0, 168.0);
pub const CONFIRM_SIZE: (f32, f32) = (460.0, 300.0);
pub const NOTICE_BUTTON: &str = "Turn Back On";

pub const VIEWS: [crate::views::ViewSpec; 3] = [
    crate::views::ViewSpec {
        name: "restart-notice",
        size: NOTICE_SIZE,
        about:
            "the notice after a daemon restart: Sessions, Logins and Vault were on (made-up state)",
    },
    crate::views::ViewSpec {
        name: "restart-notice-confirm",
        size: CONFIRM_SIZE,
        about: "the restart notice's one confirmation, naming each switch (made-up state)",
    },
    crate::views::ViewSpec {
        name: "restart-notice-confirm-all",
        size: (CONFIRM_SIZE.0, 532.0),
        about: "the confirmation with all seven switches: the list scrolls, the buttons stay (made-up state)",
    },
];
pub const CONFIRM_TITLE: &str = "Turn These Back On?";

const LATE_FOR: Duration = Duration::from_secs(300);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Restart {
    heard: bool,
    remembered: BTreeSet<Area>,
    seen_on: BTreeSet<Area>,
    offered: BTreeSet<Area>,
    quiet: BTreeSet<Area>,
    off: BTreeSet<Area>,
    failed: BTreeMap<Area, String>,
    ask: Option<Ask>,
    picked: BTreeSet<Area>,
    sent: BTreeMap<Area, Instant>,
    undo: BTreeSet<Area>,
    stalled: bool,
}

impl Restart {
    pub fn remember(&mut self, loaded: Loaded) {
        self.ask = loaded.ask;
        self.remembered = loaded.on;
        for area in self.choosing() {
            self.offer_off(area);
        }
    }

    pub fn hears(&mut self) {
        self.heard = true;
    }

    fn offer_off(&mut self, area: Area) {
        let was_on = self.seen_on.contains(&area) || self.remembered.contains(&area);
        if was_on && !self.quiet.contains(&area) {
            self.offered.insert(area);
        }
    }

    fn still_picked(&self, area: Area) -> bool {
        self.ask.is_some() && self.picked.contains(&area)
    }

    fn is_on(&mut self, area: Area) {
        if self.still_picked(area) {
            self.sent.remove(&area);
        }
        self.off.remove(&area);
        self.failed.remove(&area);
        self.picked.remove(&area);
        self.offered.remove(&area);
    }

    pub fn observe(&mut self, area: Area, said: Said) {
        match said {
            Said::Detached => {}
            Said::On => {
                self.is_on(area);
                if !self.quiet.contains(&area) {
                    self.seen_on.insert(area);
                }
            }
            Said::Off => {
                self.off.insert(area);
                self.offer_off(area);
            }
        }
    }

    pub fn came_on(&mut self, area: Area, restored: bool) -> bool {
        let late = !self.still_picked(area)
            && self
                .sent
                .remove(&area)
                .is_some_and(|at| at.elapsed() < LATE_FOR);
        let unwanted =
            late || self.undo.contains(&area) || (restored && self.quiet.contains(&area));
        self.is_on(area);
        if unwanted {
            self.undo.insert(area);
            self.quiet.insert(area);
        } else {
            self.seen_on.insert(area);
            self.quiet.remove(&area);
        }
        !unwanted
    }

    pub fn went_off(&mut self, area: Area) {
        self.offered.remove(&area);
        self.failed.remove(&area);
        self.picked.remove(&area);
        self.undo.remove(&area);
        self.seen_on.remove(&area);
        self.remembered.remove(&area);
        self.quiet.insert(area);
    }

    pub fn wants(&mut self, area: Area) {
        self.sent.remove(&area);
        self.undo.remove(&area);
    }

    pub fn undo(&self) -> Vec<Area> {
        self.undo.iter().copied().collect()
    }

    pub fn applying(&mut self, areas: &[Area]) {
        self.stalled = false;
        let now = Instant::now();
        self.sent.extend(areas.iter().map(|area| (*area, now)));
    }

    pub fn dismiss(&mut self) {
        let offered = std::mem::take(&mut self.offered);
        self.quiet.extend(offered);
        self.failed.clear();
        self.answer();
    }

    pub fn fail(&mut self, area: Area, why: String) {
        self.sent.remove(&area);
        self.offered.insert(area);
        self.failed.insert(area, why);
    }

    pub fn lost(&mut self) {
        self.heard = false;
        self.offered.clear();
        self.failed.clear();
        if self.ask.is_none() {
            self.off.clear();
        }
    }

    pub fn due(&self) -> Vec<Area> {
        let fresh = self.offered.iter().filter(|a| !self.failed.contains_key(a));
        fresh.filter(|_| self.heard).copied().collect()
    }

    pub fn asking(&self) -> Option<&Ask> {
        self.ask
            .as_ref()
            .filter(|_| self.failed.is_empty() && !self.off.is_empty())
    }

    pub fn choosing(&self) -> Vec<Area> {
        self.off.iter().copied().collect()
    }

    pub fn pick(&mut self, area: Area) {
        if !self.picked.remove(&area) {
            self.picked.insert(area);
        }
    }

    pub fn stalled(&self) -> bool {
        self.stalled
    }

    pub fn picked(&self) -> Vec<Area> {
        self.picked.iter().copied().collect()
    }

    pub fn answer(&mut self) {
        self.ask = None;
        self.picked.clear();
        self.stalled = false;
    }

    pub fn shows(&self) -> bool {
        !self.failed.is_empty() || self.asking().is_some()
    }

    pub fn reasons(&self) -> Vec<String> {
        self.failed
            .iter()
            .map(|(a, why)| format!("{}: {why}", a.title()))
            .collect()
    }

    pub fn offer(&self) -> Vec<Area> {
        self.offered.iter().copied().collect()
    }

    pub fn banner(&self) -> Option<String> {
        let names: Vec<&str> = self.offered.iter().map(|a| a.title()).collect();
        match names.len() {
            0 => None,
            1 => Some(format!("Notchling restarted: {} is off", names[0])),
            _ => Some(format!("Notchling restarted: {} are off", names.join(", "))),
        }
    }

    pub fn confirm(&self) -> Option<Confirm> {
        if self.offered.is_empty() {
            return None;
        }
        let mut lines: Vec<String> = self
            .offered
            .iter()
            .map(|a| a.meaning().to_owned())
            .collect();
        lines.push(
            "Each one was off because the daemon started again. Nothing is turned on until you confirm here."
                .into(),
        );
        Some(Confirm {
            title: CONFIRM_TITLE,
            lines,
            ok: NOTICE_BUTTON,
            areas: self.offer(),
        })
    }
}

enum Save {
    Set(Area, bool),
    Answered(Vec<Area>),
    Flush(Sender<()>),
}

#[derive(Default)]
pub struct RestartNotice {
    state: Mutex<Restart>,
    memory: Mutex<Memory>,
    saver: Option<Sender<Save>>,
}

impl RestartNotice {
    pub fn for_run(root: Option<&DataRoot>) -> Arc<RestartNotice> {
        match root.filter(|r| r.fixture.is_none()) {
            Some(root) => RestartNotice::keeping(crate::remembered::for_run(root)),
            None => Arc::default(),
        }
    }

    pub fn keeping(mut store: Box<dyn SwitchStore>) -> Arc<RestartNotice> {
        let (saver, saves) = channel();
        let notice = Arc::new(RestartNotice {
            saver: Some(saver),
            ..RestartNotice::default()
        });
        let kept = Arc::downgrade(&notice);
        let spawned = std::thread::Builder::new()
            .name("notchling-switch-choices".into())
            .spawn(move || {
                let loaded = store.load();
                if let Some(notice) = kept.upgrade() {
                    notice.set_memory(store.memory());
                    notice.with(|r| r.remember(loaded));
                }
                for save in saves {
                    match save {
                        Save::Set(area, on) => store.set(area, on),
                        Save::Answered(on) => store.answered(&on),
                        Save::Flush(done) => {
                            let _ = done.send(());
                        }
                    }
                    if let Some(notice) = kept.upgrade() {
                        notice.set_memory(store.memory());
                    }
                }
            });
        if spawned.is_err() {
            notice.set_memory(Memory::NotKept);
        }
        notice
    }

    fn with<T>(&self, f: impl FnOnce(&mut Restart) -> T) -> T {
        f(&mut self.state.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn set_memory(&self, memory: Memory) {
        *self.memory.lock().unwrap_or_else(|e| e.into_inner()) = memory;
    }

    pub fn memory(&self) -> Memory {
        *self.memory.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, save: Save) {
        if let Some(saver) = &self.saver {
            let _ = saver.send(save);
        }
    }

    pub fn flush(&self, within: Duration) -> bool {
        let (done, heard) = channel();
        self.save(Save::Flush(done));
        heard.recv_timeout(within).is_ok()
    }

    pub fn hears(&self, turned_off: &[Area]) {
        for area in turned_off {
            self.chose(*area, false);
        }
        self.with(Restart::hears);
    }

    pub fn observe(&self, area: Area, said: Said) {
        self.with(|r| r.observe(area, said));
    }

    pub fn chose(&self, area: Area, on: bool) {
        self.with(|r| {
            if !on {
                r.went_off(area);
            } else if !r.came_on(area, false) {
                return;
            }
            self.save(Save::Set(area, on));
        });
    }

    pub fn restored(&self, area: Area) {
        self.with(|r| r.came_on(area, true));
    }

    pub fn changed(&self, area: Area, on: bool, restored: bool) {
        if on && restored {
            self.restored(area);
        } else {
            self.chose(area, on);
        }
    }

    pub fn wants(&self, area: Area) {
        self.with(|r| r.wants(area));
    }

    pub fn dismiss(&self) {
        self.with(Restart::dismiss);
    }

    pub fn fail(&self, area: Area, why: String) {
        self.with(|r| r.fail(area, why));
    }

    pub fn lost(&self) {
        self.with(Restart::lost);
    }

    pub fn pick(&self, area: Area) {
        self.with(|r| r.pick(area));
    }

    pub fn answer(&self) {
        self.with(Restart::answer);
    }

    pub fn answered(&self, on: &[Area]) {
        self.save(Save::Answered(on.to_vec()));
    }

    pub fn applying(&self, areas: &[Area]) {
        self.with(|r| r.applying(areas));
    }

    pub fn stall(&self) {
        self.with(|r| r.stalled = true);
    }

    pub fn never_landed(&self, areas: &[Area]) {
        self.with(|r| r.sent.retain(|area, _| !areas.contains(area)));
    }

    #[cfg(test)]
    pub fn remember(&self, loaded: Loaded) {
        self.with(|r| r.remember(loaded));
    }

    pub fn state(&self) -> Restart {
        self.with(|r| r.clone())
    }
}

pub trait TurnOn: Send + Sync {
    fn turn_on(&self, area: Area) -> Result<(), String>;

    fn restore(&self, area: Area) -> Result<(), String> {
        self.turn_on(area)
    }

    fn turn_off(&self, _: Area) -> Result<(), String> {
        Ok(())
    }

    fn reached(&self) -> bool {
        true
    }

    fn gone(&self) -> bool {
        false
    }

    fn answered(&self) {}
}

pub struct LiveTurnOn {
    pub actions: Arc<Actions>,
    pub bridge: Arc<Bridge>,
    pub feed: Arc<SwitchFeed>,
}

impl LiveTurnOn {
    pub fn set(&self, area: Area, on: bool) -> Result<(), String> {
        if on {
            self.feed.restart().wants(area);
        }
        self.put(area, on, false)
    }

    fn put(&self, area: Area, on: bool, restored: bool) -> Result<(), String> {
        let switch = match area {
            Area::Acting => return self.actions.choose_as(on, restored).map(|_| ()),
            Area::Bridge => return self.bridge.choose_as(on, restored),
            Area::Accounts => Switch::Accounts,
            Area::Vault => Switch::Vault,
            Area::Install => Switch::Install,
            Area::Machines => Switch::Machines,
            Area::Bots => Switch::Bots,
        };
        self.feed.choose_as(switch, on, restored).map(|_| ())
    }
}

impl TurnOn for LiveTurnOn {
    fn turn_on(&self, area: Area) -> Result<(), String> {
        self.put(area, true, false)
    }

    fn restore(&self, area: Area) -> Result<(), String> {
        self.put(area, true, true)
    }

    fn turn_off(&self, area: Area) -> Result<(), String> {
        self.put(area, false, false)
    }

    fn reached(&self) -> bool {
        self.feed.reached()
    }

    fn gone(&self) -> bool {
        self.feed.gone()
    }

    fn answered(&self) {
        let switches = self.feed.switches();
        let mut on: Vec<Area> = Switch::ALL
            .into_iter()
            .filter(|s| switches.is_on(*s))
            .map(Area::of)
            .collect();
        if self.actions.acting(true) == Acting::On {
            on.push(Area::Acting);
        }
        if self.bridge.snapshot().state.is_on() {
            on.push(Area::Bridge);
        }
        self.feed.restart().answered(&on);
    }
}

pub fn restore(areas: &[Area], with: &dyn TurnOn, notice: &RestartNotice) -> Vec<String> {
    areas
        .iter()
        .filter_map(|a| match with.restore(*a) {
            Ok(()) => {
                notice.restored(*a);
                None
            }
            Err(e) => {
                if with.reached() {
                    notice.fail(*a, e.clone());
                }
                Some(format!("{}: {e}", a.title()))
            }
        })
        .collect()
}

pub fn undo_late(with: &dyn TurnOn, notice: &RestartNotice) {
    for area in notice.state().undo() {
        if with.turn_off(area).is_ok() {
            notice.chose(area, false);
        }
    }
}

pub const APPLY_WAIT: Duration = Duration::from_secs(15);

pub fn turn_on_picked(
    areas: &[Area],
    with: Arc<dyn TurnOn>,
    notice: &RestartNotice,
    wait: Duration,
) {
    notice.applying(areas);
    let Some(tried) = attempt(areas, &with, wait) else {
        notice.stall();
        if with.gone() {
            notice.never_landed(areas);
        }
        return;
    };
    for (area, result) in tried {
        if let Err(e) = result {
            notice.fail(area, e);
        }
    }
    notice.answer();
    with.answered();
}

type Tried = Vec<(Area, Result<(), String>)>;

fn attempt(areas: &[Area], with: &Arc<dyn TurnOn>, wait: Duration) -> Option<Tried> {
    let (done, heard) = channel();
    let given_up = Arc::new(AtomicBool::new(false));
    let (areas, with, stop) = (areas.to_vec(), with.clone(), given_up.clone());
    std::thread::Builder::new()
        .name("notchling-switch-picks".into())
        .spawn(move || {
            let mut tried = Vec::new();
            for area in areas {
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                let result = with.turn_on(area);
                if result.is_err() && !with.reached() {
                    return;
                }
                tried.push((area, result));
            }
            let _ = done.send(tried);
        })
        .ok()?;
    let tried = heard.recv_timeout(wait).ok();
    given_up.store(true, Ordering::SeqCst);
    tried
}

pub fn turn_back_on(areas: &[Area], with: &dyn TurnOn) -> Vec<String> {
    areas
        .iter()
        .filter_map(|a| {
            with.turn_on(*a)
                .err()
                .map(|e| format!("{}: {e}", a.title()))
        })
        .collect()
}

#[cfg(test)]
#[path = "restart_sheet_tests.rs"]
mod sheet_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn all_on() -> Loaded {
        Loaded {
            on: Area::ALL.into(),
            ask: None,
        }
    }

    struct Recorder(Mutex<Vec<Area>>);

    impl TurnOn for Recorder {
        fn turn_on(&self, area: Area) -> Result<(), String> {
            self.0.lock().unwrap().push(area);
            if area == Area::Install {
                Err("app tier only".into())
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn a_remembered_choice_only_offers_and_the_confirm_turns_on_exactly_those() {
        let mut r = Restart::default();
        r.remember(all_on());
        for area in Area::ALL {
            r.observe(area, Said::Off);
        }
        assert_eq!(r.offer(), Area::ALL.to_vec());
        assert_eq!(
            r.banner().as_deref(),
            Some("Notchling restarted: Sessions, Phone Bridge, Logins, Vault, Install, Machines, Bots are off")
        );
        let confirm = r.confirm().unwrap();
        assert_eq!(confirm.ok, NOTICE_BUTTON);
        assert_eq!(confirm.areas, Area::ALL.to_vec());
        assert!(confirm.lines[3].starts_with("Vault"), "{:?}", confirm.lines);
        let recorder = Recorder(Mutex::new(Vec::new()));
        let failed = turn_back_on(&confirm.areas, &recorder);
        assert_eq!(*recorder.0.lock().unwrap(), Area::ALL.to_vec());
        assert_eq!(failed, ["Install: app tier only"]);
    }

    #[test]
    fn a_restart_turns_back_on_what_was_on_and_offers_only_what_failed() {
        let notice = RestartNotice::default();
        notice.remember(all_on());
        for area in Area::ALL {
            notice.observe(area, Said::Off);
        }
        let recorder = Recorder(Mutex::new(Vec::new()));
        let failed = restore(&notice.state().offer(), &recorder, &notice);
        assert_eq!(*recorder.0.lock().unwrap(), Area::ALL.to_vec());
        assert_eq!(failed, ["Install: app tier only"]);
        assert_eq!(notice.state().offer(), [Area::Install]);
        notice.chose(Area::Vault, false);
        notice.observe(Area::Vault, Said::Off);
        assert!(!notice.state().offer().contains(&Area::Vault));
    }

    #[test]
    fn on_in_memory_then_off_is_a_restart_and_nothing_known_is_not() {
        let mut r = Restart::default();
        r.observe(Area::Vault, Said::On);
        r.observe(Area::Acting, Said::Off);
        r.observe(Area::Bridge, Said::Detached);
        assert_eq!(r.banner(), None, "never on, never chosen: nothing to offer");
        r.observe(Area::Vault, Said::Detached);
        assert_eq!(r.offer(), []);
        r.observe(Area::Vault, Said::Off);
        assert_eq!(r.offer(), [Area::Vault]);
        assert_eq!(
            r.banner().as_deref(),
            Some("Notchling restarted: Vault is off")
        );
        r.observe(Area::Vault, Said::On);
        assert_eq!(r.offer(), []);
    }

    #[test]
    fn the_users_off_and_a_dismissal_quiet_it_until_seen_on_again() {
        let mut r = Restart::default();
        r.observe(Area::Accounts, Said::On);
        r.went_off(Area::Accounts);
        r.observe(Area::Accounts, Said::Off);
        assert_eq!(r.offer(), [], "the user turned it off here");
        assert!(r.came_on(Area::Accounts, false));
        r.observe(Area::Accounts, Said::Off);
        assert_eq!(r.offer(), [Area::Accounts]);
        r.dismiss();
        assert_eq!(r.offer(), []);
        r.observe(Area::Accounts, Said::Off);
        assert_eq!(r.offer(), [], "dismissed");
        assert!(r.came_on(Area::Accounts, false));
        r.observe(Area::Accounts, Said::Off);
        assert_eq!(r.offer(), [Area::Accounts], "on again, then a restart");
        assert_eq!(Restart::default().confirm(), None);
    }
}
