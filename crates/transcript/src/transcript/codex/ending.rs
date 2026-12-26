use super::turns::{known, Event};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    Unknown,
    Running,
    Completed,
    Failed,
    Stopped,
}

pub fn ending(path: &str) -> Ending {
    let Some(known) = known(path) else {
        return Ending::Unknown;
    };
    if known.error.is_some() {
        return Ending::Failed;
    }
    match known.mark {
        None => Ending::Unknown,
        Some(mark) if mark.failed => Ending::Failed,
        Some(mark) => match mark.event {
            Event::Started => Ending::Running,
            Event::Complete => Ending::Completed,
            Event::Aborted => Ending::Stopped,
            Event::Error => Ending::Failed,
        },
    }
}
