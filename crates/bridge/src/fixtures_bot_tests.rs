use serde_json::Value;
use std::path::PathBuf;

fn read(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../protocol/fixtures")
        .join(format!("{name}.json"));
    serde_json::from_str(&std::fs::read_to_string(&path).expect("fixture")).expect("json")
}

#[test]
fn an_older_phone_sees_the_same_list_with_a_bot_session() {
    let mut with_bot = read("SessionsListResponse.bot");
    let plain = read("SessionsListResponse");
    let rows = with_bot["data"]["sessions"]
        .as_array_mut()
        .expect("sessions");
    assert_eq!(rows.iter().filter(|r| r.get("bot").is_some()).count(), 1);
    for row in rows.iter_mut() {
        if let Some(map) = row.as_object_mut() {
            map.remove("bot");
        }
    }
    assert_eq!(with_bot, plain);
    let parsed: notchling_protocol::generated::Session =
        serde_json::from_value(plain["data"]["sessions"][1].clone()).expect("older row");
    assert!(parsed.bot.is_none());
}
