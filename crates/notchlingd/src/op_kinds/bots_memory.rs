use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::BOTS_MEMORY_APPLY, Home::Called),
        (ops::BOTS_MEMORY_EPISODE_FORGET, Home::Called),
        (ops::BOTS_MEMORY_EPISODE_GET, Home::Quiet),
        (ops::BOTS_MEMORY_EPISODES, Home::Quiet),
        (ops::BOTS_MEMORY_FORGET, Home::Called),
        (ops::BOTS_MEMORY_GET, Home::Quiet),
        (ops::BOTS_MEMORY_NOTES, Home::Quiet),
        (ops::BOTS_MEMORY_NOTES_SET, Home::Called),
        (ops::BOTS_MEMORY_PROPOSE, Home::Called),
        (ops::BOTS_MEMORY_REBUILD, Home::Called),
        (ops::BOTS_MEMORY_SEARCH, Home::Quiet),
        (ops::BOTS_MEMORY_UNDO, Home::Called),
    ],
    reads_by_agents: &[
        ops::BOTS_MEMORY_EPISODE_GET,
        ops::BOTS_MEMORY_EPISODES,
        ops::BOTS_MEMORY_GET,
        ops::BOTS_MEMORY_NOTES,
        ops::BOTS_MEMORY_SEARCH,
    ],
    own_quiet: &[
        ops::BOTS_MEMORY_EPISODE_GET,
        ops::BOTS_MEMORY_EPISODES,
        ops::BOTS_MEMORY_GET,
        ops::BOTS_MEMORY_NOTES,
        ops::BOTS_MEMORY_SEARCH,
    ],
    never_quiet: &[
        ops::BOTS_MEMORY_APPLY,
        ops::BOTS_MEMORY_EPISODE_FORGET,
        ops::BOTS_MEMORY_FORGET,
        ops::BOTS_MEMORY_NOTES_SET,
        ops::BOTS_MEMORY_PROPOSE,
        ops::BOTS_MEMORY_REBUILD,
        ops::BOTS_MEMORY_UNDO,
    ],
    reads: &[
        ops::BOTS_MEMORY_EPISODE_GET,
        ops::BOTS_MEMORY_EPISODES,
        ops::BOTS_MEMORY_GET,
        ops::BOTS_MEMORY_NOTES,
        ops::BOTS_MEMORY_SEARCH,
    ],
    acts: &[
        ops::BOTS_MEMORY_EPISODE_FORGET,
        ops::BOTS_MEMORY_FORGET,
        ops::BOTS_MEMORY_NOTES_SET,
        ops::BOTS_MEMORY_PROPOSE,
        ops::BOTS_MEMORY_REBUILD,
    ],
    ..Family::NONE
};
