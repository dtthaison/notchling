use super::def::{parse, BrainUse, DefError, Kind};
use super::soul::ASSISTANT_DEF;

#[test]
fn the_assistant_template_parses_as_a_personal_bot_on_delegation() {
    let d = parse(ASSISTANT_DEF).expect("assistant");
    assert_eq!(d.name, "assistant");
    assert_eq!(d.kind, Kind::Personal);
    assert_eq!(d.organization, "Personal");
    assert_eq!(d.brain.using, BrainUse::Delegation);
    assert_eq!(d.brain.role, "judge");
    assert_eq!(d.tools.len(), 1);
    assert_eq!(d.tools[0].allow, vec!["fetch", "search"]);
    assert_eq!(d.caps.chat_turns_per_day, 60);
    assert_eq!(d.memory.user_chars, 1375);
    assert!(d.trigger_ids.is_empty());
}

#[test]
fn format_one_and_unknown_keys_are_refused() {
    let one = ASSISTANT_DEF.replace("format = 2", "format = 1");
    assert_eq!(parse(&one), Err(DefError::Format));
    let extra = format!("{ASSISTANT_DEF}\ncommand = \"rm -rf /\"\n");
    assert_eq!(parse(&extra), Err(DefError::Toml));
    let path = ASSISTANT_DEF.replace("[grant]", "[grant]\nhome = \"/etc\"");
    assert_eq!(parse(&path), Err(DefError::Toml));
}

#[test]
fn only_the_web_connector_without_a_secret_is_open_in_phase_one() {
    let gmail = ASSISTANT_DEF.replace("connector = \"web\"", "connector = \"gmail\"");
    assert_eq!(parse(&gmail), Err(DefError::Connector));
    let secret = ASSISTANT_DEF.replace(
        "connector = \"web\"",
        "connector = \"web\"\nsecret = \"vault:x\"",
    );
    assert_eq!(parse(&secret), Err(DefError::Secret));
    let send = ASSISTANT_DEF.replace(
        "allow = [\"search\", \"fetch\"]",
        "allow = [\"search\", \"send\"]",
    );
    assert_eq!(parse(&send), Err(DefError::Allow));
}

#[test]
fn names_roles_and_caps_come_from_closed_lists() {
    let name = ASSISTANT_DEF.replace("name = \"assistant\"", "name = \"../x\"");
    assert_eq!(parse(&name), Err(DefError::Name));
    let role = ASSISTANT_DEF.replace("role = \"judge\"", "role = \"boss\"");
    assert_eq!(parse(&role), Err(DefError::Role));
    let cap = ASSISTANT_DEF.replace("chat_turns_per_day = 60", "chat_turns_per_day = 5000");
    assert_eq!(parse(&cap), Err(DefError::Cap));
    let org = ASSISTANT_DEF.replace("organization = \"Personal\"", "organization = \"../etc\"");
    assert_eq!(parse(&org), Err(DefError::Organization));
}

#[test]
fn an_override_must_name_tools_and_delegation_must_not() {
    let over = ASSISTANT_DEF.replace("use = \"delegation\"", "use = \"override\"");
    assert_eq!(parse(&over), Err(DefError::Override));
    let with = over.replace(
        "routine_role = \"read\"",
        "routine_role = \"read\"\n[[brain.tool]]\nname = \"claude\"\naccounts = [\"work\"]",
    );
    let d = parse(&with).expect("override");
    assert_eq!(d.brain.using, BrainUse::Override);
    assert_eq!(d.brain.tools[0].accounts, vec!["work"]);
    let both = ASSISTANT_DEF.replace(
        "routine_role = \"read\"",
        "routine_role = \"read\"\n[[brain.tool]]\nname = \"claude\"\naccounts = [\"work\"]",
    );
    assert_eq!(parse(&both), Err(DefError::Override));
    let bad = with.replace("name = \"claude\"", "name = \"gemini\"");
    assert_eq!(parse(&bad), Err(DefError::BrainTool));
}
