use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Start,
    Say,
    Stop,
    Interrupt,
    Remove,
    Resume,
    Continue,
    Choose,
    Run,
    Pick,
    Browse,
    Tune,
}

const ALL_ACTIONS: [Action; 12] = [
    Action::Start,
    Action::Say,
    Action::Stop,
    Action::Interrupt,
    Action::Remove,
    Action::Resume,
    Action::Continue,
    Action::Choose,
    Action::Run,
    Action::Pick,
    Action::Browse,
    Action::Tune,
];

impl Action {
    pub fn word(self) -> &'static str {
        match self {
            Action::Start => "start",
            Action::Say => "say",
            Action::Stop => "stop",
            Action::Interrupt => "interrupt",
            Action::Remove => "remove",
            Action::Resume => "resume",
            Action::Continue => "continue",
            Action::Choose => "choose",
            Action::Run => "run",
            Action::Pick => "pick",
            Action::Browse => "browse",
            Action::Tune => "tune",
        }
    }

    pub fn parse(word: &str) -> Option<Action> {
        ALL_ACTIONS.into_iter().find(|a| a.word() == word)
    }

    pub(super) fn drives(self) -> bool {
        matches!(
            self,
            Action::Choose | Action::Run | Action::Pick | Action::Browse | Action::Tune
        )
    }

    pub(super) fn kind(self) -> &'static str {
        match self {
            Action::Stop | Action::Interrupt => SESSION_STOP,
            _ => SESSION,
        }
    }

    pub(super) fn op(self) -> &'static str {
        match self {
            Action::Start => ops::SESSION_START,
            Action::Say => ops::SESSION_SAY,
            Action::Stop | Action::Interrupt => ops::SESSION_HALT,
            Action::Remove => ops::SESSION_DISCARD,
            Action::Resume => ops::SESSION_RESUME,
            Action::Continue => ops::SESSION_CONTINUE,
            Action::Choose => ops::SESSION_CHOOSE,
            Action::Run => ops::SESSION_RUN,
            Action::Pick => ops::SESSION_PICK,
            Action::Browse => ops::SESSION_BROWSE,
            Action::Tune => ops::SESSION_TUNE,
        }
    }

    pub(super) fn line(self, change: &Value) -> &'static str {
        match self {
            Action::Start => "consent-session-start",
            Action::Say => "consent-session-say",
            Action::Stop => "consent-session-stop",
            Action::Interrupt => "consent-session-interrupt",
            Action::Remove => "consent-session-remove",
            Action::Resume => "consent-session-resume",
            Action::Continue => "consent-session-continue",
            Action::Choose => "consent-session-choose",
            Action::Run => "consent-session-run",
            Action::Pick if change["dismiss"] == json!(true) => "consent-session-dismiss",
            Action::Pick => "consent-session-pick",
            Action::Browse if change["on"] == json!(true) => "consent-session-browse-on",
            Action::Browse => "consent-session-browse-off",
            Action::Tune => "consent-session-tune",
        }
    }
}
