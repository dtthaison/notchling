use super::*;
use crate::outbox::{New, OutboxStore, Tool, Via};

fn insert(store: &OutboxStore, tool: Tool, text: &str) -> Row {
    let new = New {
        session: "s".into(),
        tool,
        text: text.into(),
        options: None,
        via: Via::Chat,
        clear_box: false,
    };
    store.insert(&new, 10).unwrap()
}

#[test]
fn an_unsure_message_known_not_to_have_arrived_is_not_sent() {
    for &why in Why::ALL {
        let expected = match why {
            Why::Lost | Why::TakenBack => Standing::NotSent,
            _ => Standing::MayBeIn,
        };
        for held in [false, true] {
            assert_eq!(standing(State::Unsure, Some(why), held), expected);
        }
    }
    assert_eq!(standing(State::Unsure, None, false), Standing::MayBeIn);
}

#[test]
fn every_other_state_stands_for_one_thing_until_an_edit_holds_it() {
    for (state, expected, held) in [
        (State::Queued, Standing::Waiting, Standing::Held),
        (State::Waiting, Standing::Waiting, Standing::Held),
        (State::Box, Standing::NotSent, Standing::Held),
        (State::Stopped, Standing::NotSent, Standing::Held),
        (State::Gone, Standing::NoSession, Standing::Held),
        (State::Sending, Standing::Sending, Standing::Sending),
        (State::InQueue, Standing::InQueue, Standing::InQueue),
    ] {
        assert_eq!(standing(state, None, false), expected, "{state:?}");
        assert_eq!(standing(state, None, true), held, "{state:?}");
    }
}

#[test]
fn rows_read_from_the_store_stand_as_lost_taken_back_or_held() {
    for &tool in Tool::ALL {
        let store = OutboxStore::in_memory_for_tests();
        let now = |id: &str, at: i64| store.get(id).unwrap().unwrap().standing(at);
        let lost = insert(&store, tool, "lost");
        let (from, why) = ([State::Queued], Some(Why::Lost));
        store
            .set_state(&lost.id, &from, State::Unsure, why, None, 20)
            .unwrap();
        assert_eq!(now(&lost.id, 30), Standing::NotSent, "{tool:?}");
        let back = insert(&store, tool, "taken back");
        store.take(&back.id, 20).unwrap().unwrap();
        assert!(store.take_back(&back.id, 20).unwrap());
        assert_eq!(now(&back.id, 30), Standing::NotSent, "{tool:?}");
        let edited = insert(&store, tool, "edited");
        store.hold(&edited.id, Some(100), 20).unwrap();
        assert_eq!(now(&edited.id, 99), Standing::Held, "{tool:?}");
        assert_eq!(now(&edited.id, 100), Standing::Waiting, "{tool:?}");
    }
}
