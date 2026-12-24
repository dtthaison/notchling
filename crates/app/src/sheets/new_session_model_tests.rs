use super::*;
use crate::acting::Acting;
use crate::sheets::new_session_agent::AgentDefaults;
use serde_json::json;

fn endpoint(name: &str, count: usize) -> crate::accounts::agent::Endpoint {
    let models: Vec<String> = (0..count).map(|i| format!("Model-{i}")).collect();
    let row = json!({"name": name, "url": format!("https://{name}.test/v1"), "models": models});
    parse_endpoint(&row).unwrap()
}

fn sheet(count: usize) -> NewSession {
    let defaults = AgentDefaults {
        picked: Some("fly".to_owned()),
        ..AgentDefaults::default()
    };
    let rows = [endpoint("fly", count), endpoint("work", 2)];
    let mut sheet = NewSession::new(Vec::new(), vec!["/h/work/api".to_owned()], "/h")
        .with_agent(&rows, &defaults, None);
    sheet.pick_folder(0);
    sheet.agent.trusted.insert("/h/work/api".to_owned());
    sheet
}

fn answer(models: &[&str], ok: bool, error: Option<&str>) -> Value {
    json!({"endpoint": {"name": "fly", "models": models}, "models": [],
        "probe": {"ok": ok, "reachable": true, "error": error}})
}

fn shown(sheet: &NewSession) -> Vec<&str> {
    let models = sheet.agent_models();
    let rows = sheet.model_rows().rows;
    rows.into_iter().map(|i| models[i].as_str()).collect()
}

#[test]
fn a_long_list_shows_a_few_models_and_typing_finds_the_rest() {
    let mut sheet = sheet(78);
    assert_eq!(sheet.model_rows().rows, (0..SHOWN).collect::<Vec<_>>());
    assert_eq!(sheet.model_rows().more, 70);
    assert_eq!(sheet.model_rows().enter, None);
    assert_eq!(sheet.model_rows().unlisted, None);
    sheet.type_model("model-7");
    assert_eq!(shown(&sheet)[..3], ["Model-7", "Model-70", "Model-71"]);
    assert_eq!(sheet.model_rows().more, 1);
    assert_eq!(sheet.model_rows().enter, Some(7));
    sheet.type_model("Model-77");
    assert_eq!(sheet.model_rows().enter, Some(77));
    sheet.type_model(" 77 mod ");
    assert_eq!(shown(&sheet), ["Model-77"]);
    assert_eq!(sheet.model_rows().unlisted, None);
    assert!(sheet.enter_model().is_none());
    assert_eq!(sheet.agent_model(), Some("Model-77"));
    assert_eq!(sheet.agent.field, ModelField::default());
    assert_eq!(shown(&sheet)[..2], ["Model-77", "Model-0"]);
    assert_eq!(sheet.model_rows().more, 69);
}

#[test]
fn the_exact_name_is_shown_first_when_many_longer_names_come_before_it() {
    let mut sheet = sheet(2);
    let mut names: Vec<String> = (0..12).map(|i| format!("free-{i}")).collect();
    names.push("free".to_owned());
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    sheet.learn_models("fly", "free", &answer(&names, true, None));
    sheet.type_model("free");
    let rows = sheet.model_rows();
    assert_eq!(rows.enter, Some(12));
    assert_eq!(rows.rows[..3], [12, 0, 1]);
    assert_eq!((rows.rows.len(), rows.more), (SHOWN + 1, 4));
    sheet.type_model("free-1");
    assert_eq!(shown(&sheet), ["free-1", "free-10", "free-11"]);
}

#[test]
fn an_endpoint_that_changed_during_the_check_is_said_and_nothing_is_picked() {
    let mut sheet = sheet(2);
    sheet.type_model("free");
    sheet.check_model().unwrap();
    let elsewhere = answer(&["Model-0", "Model-1"], true, None);
    sheet.model_checked("fly", "free", Ok(elsewhere));
    assert_eq!(sheet.agent_model(), Some("Model-0"));
    assert_eq!(sheet.agent.field.typed, "free");
    assert_eq!(
        sheet.agent.field.said,
        Some(t::chat::sheet_agent_model_changed("fly", "free"))
    );
}

#[test]
fn a_typed_name_is_offered_unless_the_list_has_it() {
    let mut sheet = sheet(3);
    let unlisted = |sheet: &mut NewSession, text: &str| {
        sheet.type_model(text);
        sheet.model_rows().unlisted
    };
    assert_eq!(unlisted(&mut sheet, "Model-1"), None);
    assert_eq!(unlisted(&mut sheet, " free-1 ").as_deref(), Some("free-1"));
    assert_eq!(unlisted(&mut sheet, "Model").as_deref(), Some("Model"));
    assert_eq!(unlisted(&mut sheet, "two words"), None);
    assert_eq!(unlisted(&mut sheet, &"m".repeat(LONGEST + 1)), None);
    assert_eq!(unlisted(&mut sheet, "  "), None);
}

#[test]
fn the_endpoint_is_asked_once_and_start_waits_for_its_answer() {
    let mut sheet = sheet(2);
    assert!(sheet.start_control(Acting::On).enabled);
    sheet.type_model("free");
    let request = sheet.enter_model().unwrap();
    assert_eq!(request.op, notchling_local_api::ops::AGENT_ENDPOINT_TEST);
    assert_eq!(request.args, json!({"name": "fly", "model": "free"}));
    assert_eq!(sheet.agent.field.checking.as_deref(), Some("free"));
    assert!(sheet.check_model().is_none());
    assert!(!sheet.start_control(Acting::On).enabled);

    let reply = answer(&["free", "Model-0", "Model-1"], true, None);
    sheet.model_checked("fly", "free", Ok(reply));
    assert_eq!(sheet.agent_model(), Some("free"));
    assert_eq!(sheet.agent.field, ModelField::default());
    let start = sheet.start().unwrap();
    assert_eq!(start.args["model"], "free");
}

#[test]
fn a_busy_model_is_picked_and_the_endpoints_words_are_shown() {
    let mut sheet = sheet(2);
    sheet.type_model("free");
    sheet.check_model().unwrap();
    let reply = answer(
        &["free", "Model-0"],
        false,
        Some("Free capacity unavailable."),
    );
    sheet.model_checked("fly", "free", Ok(reply));
    assert_eq!(sheet.agent_model(), Some("free"));
    assert_eq!(
        sheet.agent.field.said,
        Some(t::chat::sheet_agent_model_busy(
            "fly",
            "Free capacity unavailable."
        ))
    );
    assert!(sheet.start_control(Acting::On).enabled);
}

#[test]
fn a_refused_model_keeps_the_pick_and_the_typed_name() {
    let mut sheet = sheet(2);
    sheet.pick_model(1);
    let mut said = |reply: Result<Value, String>| {
        sheet.type_model("typo");
        sheet.check_model().unwrap();
        sheet.model_checked("fly", "typo", reply);
        assert_eq!(sheet.agent_model(), Some("Model-1"));
        assert_eq!(sheet.agent.field.typed, "typo");
        assert_eq!(sheet.agent.field.checking, None);
        sheet.agent.field.said.clone().unwrap()
    };
    let unknown = answer(&["Model-0", "Model-1"], false, Some("No such model."));
    assert_eq!(
        said(Ok(unknown)),
        t::chat::sheet_agent_model_said("fly", "No such model.")
    );
    let silent = answer(&["Model-0", "Model-1"], false, None);
    assert_eq!(
        said(Ok(silent)),
        t::chat::sheet_agent_model_refused("fly", "typo")
    );
    assert_eq!(
        said(Err("Notchling is off.".to_owned())),
        "Notchling is off."
    );
    let mut unreached = answer(&["Model-0", "Model-1"], false, Some("The key is gone."));
    unreached["probe"]["reachable"] = json!(false);
    assert_eq!(said(Ok(unreached)), "The key is gone.");
}

#[test]
fn a_late_answer_changes_the_list_and_never_the_pick() {
    let reply = || Ok(answer(&["free", "Model-0", "Model-1"], true, None));
    let mut other = sheet(2);
    other.type_model("free");
    other.check_model().unwrap();
    other.pick_model(1);
    other.model_checked("fly", "free", reply());
    assert_eq!(other.agent_model(), Some("Model-1"));
    assert_eq!(other.agent_models()[0], "free");

    let mut moved = sheet(2);
    moved.type_model("free");
    moved.check_model().unwrap();
    moved.pick_account(1);
    assert_eq!(moved.agent.field, ModelField::default());
    moved.model_checked("fly", "free", reply());
    assert_eq!(moved.agent_endpoint(), Some("work"));
    assert_eq!(moved.agent_model(), Some("Model-0"));
    moved.pick_account(0);
    assert_eq!(moved.agent_models().len(), 3);

    let mut typing = sheet(2);
    typing.type_model("free");
    typing.check_model().unwrap();
    typing.type_model("free-2");
    typing.model_checked("fly", "free", reply());
    assert_eq!(typing.agent.field.typed, "free-2");
    assert_eq!(typing.agent_model(), Some("Model-0"));
}

#[test]
fn an_endpoint_without_a_list_takes_a_typed_model() {
    let mut sheet = sheet(0);
    assert!(!sheet.start_control(Acting::On).enabled);
    sheet.type_model("only");
    sheet.enter_model().unwrap();
    sheet.model_checked("fly", "only", Ok(answer(&["only"], true, None)));
    assert_eq!(sheet.agent_model(), Some("only"));
    assert!(sheet.start_control(Acting::On).enabled);
}
