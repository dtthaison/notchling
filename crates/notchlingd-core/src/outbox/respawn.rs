use notchling_engine::control::ControlError;
use notchling_engine::inbox::clean_reason;
use notchling_engine::reply::exec::Failure;
use notchling_events::kinds::agents::RespawnEnd;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub(crate) end: RespawnEnd,
    pub(crate) why: String,
}

impl Refusal {
    pub(crate) fn of(error: &ControlError) -> Refusal {
        Refusal {
            end: match error {
                ControlError::TimedOut(_) => RespawnEnd::TimedOut,
                _ => RespawnEnd::Refused,
            },
            why: shown(&error.to_string(), None),
        }
    }
}

pub(crate) fn shown(text: &str, refusal: Option<&Refusal>) -> String {
    clean_reason(&crate::search_redact::mask(text))
        .or_else(|| refusal.map(|refusal| refusal.why.clone()))
        .unwrap_or_else(|| notchling_locale::chat::outbox_ended_unresumable().to_string())
}

pub(crate) fn kept(failure: &Failure) -> Failure {
    match failure {
        Failure::Wake(why) => Failure::Wake(shown(why, None)),
        Failure::Untrusted(why) => Failure::Untrusted(shown(why, None)),
        other => other.clone(),
    }
}
