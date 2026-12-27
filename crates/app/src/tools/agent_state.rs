use notchling_engine::tools::agy::{ConfigOption, ConfigValue};
use notchling_locale as t;
use serde_json::Value;

use super::agy_options::parse_host_options;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HostState {
    pub unavailable: bool,
    pub open: bool,
    pub working: bool,
    pub compacting: bool,
    pub terminal: bool,
    pub options: Vec<ConfigOption>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    pub model: Option<String>,
    pub mode: Option<String>,
    pub effort: Option<String>,
}

pub fn in_force(
    path: &str,
    meta: &notchling_engine::transcript::agent::Meta,
    window: Option<&notchling_engine::transcript::model::SessionFacts>,
) -> Kept {
    let tail = notchling_engine::transcript::agent::tail(path);
    let word = |last: Option<String>, lately: Option<&String>, first: &str| {
        let kept = |word: &String| !word.is_empty();
        last.filter(kept)
            .or_else(|| lately.filter(|w| kept(w)).cloned())
            .or_else(|| Some(first.to_owned()).filter(kept))
    };
    Kept {
        model: word(
            tail.model,
            window.and_then(|w| w.model.as_ref()),
            &meta.model,
        ),
        mode: word(tail.mode, window.and_then(|w| w.mode.as_ref()), &meta.mode),
        effort: tail
            .effort
            .or_else(|| window.and_then(|w| w.effort.clone()))
            .filter(|word| !word.is_empty()),
    }
}

pub const MODE_PLAN: &str = "plan";
pub const MODE_ASK: &str = "ask";
pub const MODE_EDITS: &str = "edits";
pub const MODE_FULL: &str = "full";
pub const MODE_AUTO: &str = "auto";
pub const EFFORT_DEFAULT: &str = "default";
pub const EFFORTS: [&str; 4] = ["low", "medium", "high", "off"];

fn mode_name(mode: &str) -> &'static str {
    match mode {
        MODE_PLAN => t::chat::notchling_mode_plan(),
        MODE_EDITS => t::chat::notchling_mode_edits(),
        MODE_FULL => t::chat::notchling_mode_full(),
        MODE_AUTO => t::chat::notchling_mode_auto(),
        _ => t::chat::notchling_mode_ask(),
    }
}

fn effort_name(effort: &str) -> &'static str {
    match effort {
        "low" => t::chat::notchling_effort_low(),
        "medium" => t::chat::notchling_effort_medium(),
        "high" => t::chat::notchling_effort_high(),
        "off" => t::chat::notchling_effort_off(),
        _ => t::chat::notchling_effort_default(),
    }
}

pub const POLLS: u8 = 8;

#[derive(Debug, Default)]
struct Row {
    seen: Option<(i64, bool, u64)>,
    changes: u64,
    seq: u64,
    polls: u8,
    closing: bool,
}

#[derive(Debug, Default)]
pub struct Track {
    next: u64,
    rows: std::collections::HashMap<String, Row>,
    pub rows_open: std::collections::HashMap<String, bool>,
}

impl Track {
    pub fn forget(&mut self, id: &str) {
        self.next += 1;
        let row = self.rows.entry(id.to_owned()).or_default();
        row.seq = self.next;
        row.seen = None;
        row.polls = 0;
    }

    pub fn reset(&mut self, id: &str) {
        self.rows.remove(id);
    }

    pub fn heard(&mut self, id: &str, changes: u64) {
        let row = self.rows.entry(id.to_owned()).or_default();
        if row.changes != changes {
            row.changes = changes;
            if changes > 0 {
                row.seen = None;
            }
        }
    }

    pub fn closing(&mut self, id: &str) {
        self.rows.entry(id.to_owned()).or_default().closing = true;
    }

    pub fn start(&mut self, id: &str, key: (i64, bool, u64)) -> Option<u64> {
        let row = self.rows.entry(id.to_owned()).or_default();
        if row.seen == Some(key) {
            return None;
        }
        row.seen = Some(key);
        self.next += 1;
        row.seq = self.next;
        Some(self.next)
    }

    pub fn current(&self, id: &str, seq: u64) -> bool {
        self.rows.get(id).is_some_and(|row| row.seq == seq)
    }

    pub fn again(&mut self, id: &str) {
        if let Some(row) = self.rows.get_mut(id) {
            row.seen = None;
        }
    }

    pub fn wants_another(&mut self, id: &str, host: &HostState) -> bool {
        let Some(row) = self.rows.get_mut(id) else {
            return false;
        };
        let settling = (host.open && host.options.is_empty()) || (row.closing && host.open);
        if !settling {
            row.closing = false;
            row.polls = 0;
            return false;
        }
        if row.polls >= POLLS {
            row.closing = false;
            return false;
        }
        row.polls += 1;
        true
    }
}

pub fn resolve(state: Option<&Value>, held: bool) -> HostState {
    match state {
        Some(state) => parse(state, held),
        None => HostState {
            unavailable: true,
            terminal: held,
            ..HostState::default()
        },
    }
}

pub fn parse(state: &Value, terminal: bool) -> HostState {
    let flag = |key: &str| state.get(key).and_then(Value::as_bool).unwrap_or(false);
    let open = flag("open");
    HostState {
        unavailable: false,
        open,
        working: open && flag("working"),
        compacting: open && flag("compacting"),
        terminal: terminal && !open,
        options: parse_host_options(state),
    }
}

fn option(id: &str, name: &str, current: &str, values: &[(&str, &str)]) -> ConfigOption {
    ConfigOption {
        id: id.to_owned(),
        name: name.to_owned(),
        current: current.to_owned(),
        values: values
            .iter()
            .map(|(value, name)| ConfigValue {
                value: (*value).to_owned(),
                name: (*name).to_owned(),
            })
            .collect(),
    }
}

pub fn closed_options(kept: &Kept) -> Vec<ConfigOption> {
    let mode = kept.mode.as_deref().unwrap_or(MODE_ASK);
    let mut modes = vec![MODE_PLAN, MODE_ASK, MODE_EDITS, MODE_AUTO];
    if mode == MODE_FULL {
        modes.push(MODE_FULL);
    }
    let modes: Vec<(&str, &str)> = modes.into_iter().map(|m| (m, mode_name(m))).collect();
    let mut efforts: Vec<(&str, &str)> = EFFORTS.iter().map(|e| (*e, effort_name(e))).collect();
    let effort = match kept.effort.as_deref() {
        Some(effort) if EFFORTS.contains(&effort) => effort,
        _ => {
            efforts.insert(0, (EFFORT_DEFAULT, effort_name(EFFORT_DEFAULT)));
            EFFORT_DEFAULT
        }
    };
    vec![
        option("mode", t::chat::notchling_option_mode(), mode, &modes),
        option(
            "effort",
            t::chat::notchling_option_effort(),
            effort,
            &efforts,
        ),
    ]
}

pub fn is_start_only(config: &str, value: &str) -> bool {
    (config == "mode" && value == MODE_FULL) || (config == "effort" && value == EFFORT_DEFAULT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hosted() -> Value {
        json!({"id": "notchling:a1", "open": true, "working": true, "options": [
            {"id": "model", "name": "Model", "current": "m1", "values": [
                {"value": "m1", "name": "m1"}, {"value": "m2", "name": "m2"}]},
            {"id": "mode", "name": "Mode", "current": "ask", "values": [
                {"value": "plan", "name": "Plan"}, {"value": "ask", "name": "Ask"}]},
            {"id": "effort", "name": "Effort", "current": "default", "values": [
                {"value": "default", "name": "The model's own"}, {"value": "low", "name": "low"}]}
        ]})
    }

    #[test]
    fn a_hosted_state_carries_the_host_options_and_whether_a_turn_runs() {
        let state = parse(&hosted(), false);
        assert!(state.open && state.working && !state.terminal);
        assert_eq!(
            state
                .options
                .iter()
                .map(|o| o.id.as_str())
                .collect::<Vec<_>>(),
            ["model", "mode", "effort"]
        );
    }

    #[test]
    fn a_closed_host_has_no_options_and_a_held_lease_means_a_terminal() {
        let closed = json!({"id": "notchling:a1", "open": false, "working": false, "options": []});
        assert_eq!(parse(&closed, false), HostState::default());
        assert!(parse(&closed, true).terminal);
        assert!(!parse(&hosted(), true).terminal);
    }

    #[test]
    fn a_closed_session_offers_the_modes_and_efforts_it_can_save() {
        let options = closed_options(&Kept {
            mode: Some("plan".into()),
            effort: Some("high".into()),
            ..Kept::default()
        });
        assert_eq!(options[0].current, "plan");
        assert_eq!(options[0].values.len(), 4);
        assert!(options[0].values.iter().any(|v| v.value == "auto"));
        assert_eq!(options[1].current, "high");
        let full = closed_options(&Kept {
            mode: Some("full".into()),
            ..Kept::default()
        });
        assert!(full[0].values.iter().any(|v| v.value == "full"));
    }

    #[test]
    fn full_and_the_default_effort_are_shown_but_never_sent() {
        assert!(is_start_only("mode", "full"));
        assert!(is_start_only("effort", "default"));
        assert!(!is_start_only("mode", "plan"));
        assert!(!is_start_only("effort", "high"));
        assert!(!is_start_only("model", "full"));
    }

    #[test]
    fn a_closed_session_with_no_saved_effort_shows_the_default_not_an_empty_label() {
        let options = closed_options(&Kept::default());
        let effort = &options[1];
        assert_eq!(effort.current, "default");
        assert_eq!(effort.current_name(), t::chat::notchling_effort_default());
        assert!(!effort.current_name().is_empty());
        let saved = closed_options(&Kept {
            effort: Some("high".into()),
            ..Kept::default()
        });
        assert_eq!(saved[1].current, "high");
        assert!(saved[1].values.iter().all(|v| v.value != "default"));
    }

    #[test]
    fn the_names_come_from_the_locale() {
        let options = closed_options(&Kept::default());
        assert_eq!(options[0].name, t::chat::notchling_option_mode());
        assert_eq!(options[0].values[0].name, t::chat::notchling_mode_plan());
        assert_eq!(options[1].name, t::chat::notchling_option_effort());
    }

    #[test]
    fn a_failed_read_is_unavailable_and_still_sees_a_terminal() {
        let lost = resolve(None, false);
        assert!(lost.unavailable && !lost.terminal && !lost.open);
        let held = resolve(None, true);
        assert!(held.unavailable && held.terminal);
        assert!(!resolve(Some(&hosted()), false).unavailable);
    }

    #[test]
    fn a_track_ignores_the_same_key_and_drops_older_answers() {
        let mut track = Track::default();
        let first = track.start("a", (5, false, 1)).unwrap();
        assert!(track.start("a", (5, false, 1)).is_none());
        let second = track.start("a", (5, true, 1)).unwrap();
        assert!(!track.current("a", first));
        assert!(track.current("a", second));
        track.forget("a");
        assert!(!track.current("a", second));
        assert!(track.start("a", (5, true, 1)).is_some());
    }

    #[test]
    fn a_track_keeps_each_session_apart() {
        let mut track = Track::default();
        let a = track.start("a", (1, false, 1)).unwrap();
        let b = track.start("b", (1, false, 1)).unwrap();
        track.forget("b");
        track.closing("b");
        assert!(track.current("a", a));
        assert!(!track.current("b", b));
        assert!(track.start("a", (1, false, 1)).is_none());
        let open = HostState {
            open: true,
            ..parse(&hosted(), false)
        };
        assert!(!track.wants_another("a", &open));
        assert!(track.wants_another("b", &open));
        track.reset("a");
        assert!(!track.current("a", a));
    }

    #[test]
    fn a_track_asks_again_while_a_host_opens_or_closes_and_gives_up() {
        let mut track = Track::default();
        track.start("a", (0, false, 1));
        let opening = HostState {
            open: true,
            ..HostState::default()
        };
        assert!(track.wants_another("a", &opening));
        let ready = parse(&hosted(), false);
        assert!(!track.wants_another("a", &ready));
        track.closing("a");
        assert!(track.wants_another("a", &ready));
        let closed = HostState::default();
        assert!(!track.wants_another("a", &closed));
        track.closing("a");
        for _ in 0..POLLS {
            assert!(track.wants_another("a", &ready));
        }
        assert!(!track.wants_another("a", &ready));
    }

    #[test]
    fn what_is_in_force_falls_back_from_the_tail_to_the_window_to_the_start() {
        let dir = crate::testutil::Scratch::new("in-force-chain");
        let meta_line = r#"{"v":1,"t":"meta","id":"a1","cwd":"/w","endpoint":"p","model":"m-0","mode":"plan","ts":1}"#;
        let path = dir.write("a.jsonl", &format!("{meta_line}\n"));
        let path = path.to_string_lossy().into_owned();
        let meta = notchling_engine::transcript::agent::meta(&path).unwrap();
        let window = notchling_engine::transcript::model::SessionFacts {
            model: Some("m-2".into()),
            effort: Some("low".into()),
            ..Default::default()
        };
        let kept = in_force(&path, &meta, Some(&window));
        assert_eq!(kept.model.as_deref(), Some("m-2"));
        assert_eq!(kept.mode.as_deref(), Some("plan"));
        assert_eq!(kept.effort.as_deref(), Some("low"));
        let bare = in_force(&path, &meta, None);
        assert_eq!(bare.model.as_deref(), Some("m-0"));
        assert_eq!(bare.effort, None);
    }
}
