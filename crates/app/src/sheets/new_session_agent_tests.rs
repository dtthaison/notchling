use super::*;
use crate::accounts::agent::{Endpoint, Probe};
use crate::sheets::new_session::{accounts, NewSession, Plan};
use serde_json::json;

fn endpoint(name: &str, models: &[&str], probed: Option<&str>) -> Endpoint {
    Endpoint {
        name: name.to_owned(),
        preset: "custom".to_owned(),
        url: format!("http://{name}.test/v1"),
        host: format!("{name}.test"),
        keyless: true,
        entry: None,
        owned: false,
        models: models.iter().map(|m| (*m).to_owned()).collect(),
        probe: probed.map(|m| Probe {
            ok: true,
            reachable: true,
            model: Some(m.to_owned()),
            tools: None,
            context: None,
            error: None,
            at: 1,
        }),
        updated: 1,
    }
}

fn endpoints() -> Vec<Endpoint> {
    vec![
        endpoint("local", &["qwen", "llama"], Some("llama")),
        endpoint("work", &["gpt"], None),
        endpoint("empty", &[], None),
    ]
}

fn sheet(defaults: &AgentDefaults) -> NewSession {
    NewSession::new(
        accounts(&[], &[], &[]),
        vec!["/h/work/api".to_owned(), "/h/work/web".to_owned()],
        "/h",
    )
    .with_agent(&endpoints(), defaults, None)
}

fn trusted_sheet(defaults: &AgentDefaults) -> NewSession {
    let mut sheet = sheet(defaults);
    sheet.agent.trusted.insert("/h/work/api".to_owned());
    sheet
}

fn picked(name: &str) -> AgentDefaults {
    AgentDefaults {
        picked: Some(name.to_owned()),
        ..AgentDefaults::default()
    }
}

#[test]
fn every_endpoint_is_a_row_in_its_own_section_after_the_other_tools() {
    let sheet = sheet(&AgentDefaults::default());
    let rows: Vec<_> = sheet
        .accounts
        .iter()
        .filter(|a| a.section == Section::Notchling)
        .map(|a| (a.title.as_str(), a.detail.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("local", "local.test"),
            ("work", "work.test"),
            ("empty", "empty.test")
        ]
    );
    assert_eq!(sheet.accounts[0].section, Section::Claude);
    assert_eq!(sheet.account, Some(0));
    assert!(!sheet.agent_selected());
}

#[test]
fn the_defaults_are_preselected() {
    let sheet = sheet(&AgentDefaults {
        endpoint: Some("Work".to_owned()),
        mode: Some("edits".to_owned()),
        picked: None,
    });
    assert!(sheet.agent_selected());
    assert_eq!(sheet.accounts[sheet.account.unwrap()].title, "work");
    assert_eq!(sheet.agent_model(), Some("gpt"));
    assert_eq!(sheet.agent.mode, AgentMode::Edits);
    assert!(!sheet.agent.network);
}

#[test]
fn the_endpoint_asked_for_wins_over_the_default_and_its_probed_model_is_the_model() {
    let sheet = sheet(&AgentDefaults {
        endpoint: Some("work".to_owned()),
        mode: None,
        picked: Some("local".to_owned()),
    });
    assert_eq!(sheet.accounts[sheet.account.unwrap()].title, "local");
    assert_eq!(sheet.agent_model(), Some("llama"));
    assert_eq!(sheet.agent.mode, AgentMode::Ask);
}

#[test]
fn full_is_never_a_default_and_an_unknown_endpoint_is_ignored() {
    let sheet = sheet(&AgentDefaults {
        endpoint: Some("gone".to_owned()),
        mode: Some("full".to_owned()),
        picked: None,
    });
    assert!(!sheet.agent_selected());
    assert_eq!(sheet.agent.mode, AgentMode::Ask);
}

#[test]
fn changing_the_endpoint_resets_the_model() {
    let mut sheet = sheet(&picked("local"));
    sheet.pick_model(0);
    assert_eq!(sheet.agent_model(), Some("qwen"));
    let work = sheet.accounts.iter().position(|a| a.title == "work");
    sheet.pick_account(work.unwrap());
    assert_eq!(sheet.agent_model(), Some("gpt"));
    sheet.pick_account(0);
    assert_eq!(sheet.agent_model(), None);
    assert!(sheet.agent_ready());
}

#[test]
fn an_endpoint_with_no_models_cannot_start() {
    let sheet = sheet(&picked("empty"));
    assert!(!sheet.agent_ready());
    assert_eq!(sheet.footer(), t::chat::sheet_agent_no_models());
    assert!(!sheet.start_control(crate::acting::Acting::On).enabled);
}

#[test]
fn start_sends_the_pick_to_session_new() {
    let mut sheet = trusted_sheet(&picked("local"));
    sheet.set_mode(AgentMode::Edits);
    sheet.toggle_network();
    let request = sheet.start().expect("a request");
    assert_eq!(request.op, "session.new");
    assert_eq!(
        request.args,
        json!({
            "folder": "/h/work/api", "tool": "notchling", "endpoint": "local",
            "model": "llama", "mode": "edits", "network": true,
        })
    );
    assert_eq!(sheet.stage, Stage::Starting);
}

#[test]
fn network_is_left_out_unless_it_is_on() {
    let mut sheet = trusted_sheet(&picked("work"));
    let request = sheet.start().expect("a request");
    assert!(request.args.get("network").is_none());
    assert_eq!(request.args["mode"], "ask");
}

#[test]
fn auto_is_offered_can_be_the_default_and_starts_at_once() {
    assert!(AgentMode::ALL.contains(&AgentMode::Auto));
    assert_eq!(AgentMode::parse("Auto"), Some(AgentMode::Auto));
    let sheet = sheet(&AgentDefaults {
        endpoint: Some("work".to_owned()),
        mode: Some("auto".to_owned()),
        picked: None,
    });
    assert_eq!(sheet.agent.mode, AgentMode::Auto);
    let mut sheet = trusted_sheet(&picked("work"));
    sheet.set_mode(AgentMode::Auto);
    assert!(sheet.full_warning().is_none());
    let request = sheet.start().expect("a request");
    assert_eq!(request.args["mode"], "auto");
    assert_eq!(sheet.stage, Stage::Starting);
}

#[test]
fn full_needs_a_second_press() {
    let mut sheet = trusted_sheet(&picked("work"));
    sheet.set_mode(AgentMode::Full);
    assert_eq!(
        sheet.full_warning(),
        Some(t::chat::sheet_agent_full_warning())
    );
    assert!(sheet.plan().is_none());
    assert!(sheet.confirming());
    assert_eq!(sheet.footer(), t::chat::sheet_agent_full_confirm());
    let Some(Plan::Request(request)) = sheet.plan() else {
        panic!("the second press starts it");
    };
    assert_eq!(request.args["mode"], "full");
}

#[test]
fn changing_an_option_takes_back_the_full_confirm() {
    let mut sheet = trusted_sheet(&picked("work"));
    sheet.set_mode(AgentMode::Full);
    assert!(sheet.start().is_none());
    sheet.toggle_network();
    assert!(!sheet.confirming());
    assert!(sheet.start().is_none());
    assert!(sheet.confirming());
}

#[test]
fn an_untrusted_folder_asks_before_anything_is_sent() {
    let mut sheet = sheet(&picked("work"));
    assert!(sheet.start().is_none());
    assert_eq!(sheet.stage, Stage::Untrusted);
    assert_eq!(sheet.untrusted_folder(), Some("/h/work/api"));
    assert_eq!(sheet.footer(), t::chat::sheet_agent_untrusted());
    assert_eq!(
        sheet.trust_note("/h/work/api"),
        t::chat::sheet_agent_trust_text("/h/work/api")
    );
}

#[test]
fn trusting_sends_agent_trust_and_then_starts() {
    let mut sheet = sheet(&picked("work"));
    sheet.start();
    let request = sheet.trust().expect("a trust request");
    assert_eq!(request.op, "agent.trust");
    assert_eq!(request.args, json!({"folder": "/h/work/api"}));
    assert_eq!(sheet.stage, Stage::Trusting);
    let start = sheet.trusted(Ok(())).expect("then it starts");
    assert_eq!(start.op, "session.new");
    assert_eq!(sheet.stage, Stage::Starting);
}

#[test]
fn a_failed_trust_says_so_and_cancel_goes_back() {
    let mut sheet = sheet(&picked("work"));
    sheet.start();
    sheet.trust();
    assert!(sheet.trusted(Err("no".into())).is_none());
    assert_eq!(sheet.stage, Stage::Failed("no".into()));
    let mut sheet = self::sheet(&picked("work"));
    sheet.start();
    sheet.cancel_trust();
    assert_eq!(sheet.stage, Stage::Choosing);
}

#[test]
fn a_folder_in_the_trust_file_is_trusted() {
    let scratch = crate::testutil::Scratch::new("new-session-agent-trust");
    let folder = scratch.dir("project");
    let home = scratch.dir("agent-home");
    let folder_text = folder.to_string_lossy().into_owned();
    let make = |home: &std::path::Path| {
        NewSession::new(accounts(&[], &[], &[]), vec![folder_text.clone()], "/h").with_agent(
            &endpoints(),
            &picked("work"),
            Some(home.to_path_buf()),
        )
    };
    assert!(!make(&home).agent_trusted(&folder_text));
    notchling_agent::trust::trust(&home, &folder).expect("trust it");
    let mut sheet = make(&home);
    assert!(sheet.agent_trusted(&folder_text));
    assert!(sheet.start().is_some());
}

#[test]
fn the_footer_names_the_pick() {
    let sheet = sheet(&picked("local"));
    assert_eq!(
        sheet.footer(),
        t::chat::sheet_agent_chosen("local", "llama", "api")
    );
}

#[test]
fn the_draft_row_is_a_notchling_draft() {
    let draft = draft("/h/work/api", 77);
    assert!(draft.agent.id.starts_with("notchling-new:77"));
    assert_eq!(draft.tool, crate::chat::data::Tool::Notchling);
    assert!(crate::chat::used::is_draft(&draft.agent.id));
}

#[test]
fn the_real_row_replaces_the_draft_when_the_session_id_arrives() {
    use crate::chat::sidebar::{Pending, PendingSession};
    use crate::search::wire::SessionRef;
    use notchling_engine::search::SessionTool;
    let draft = draft("/h/work/api", 77);
    let mut real = draft.clone();
    real.agent.id = "notchling:abc".to_owned();
    let mut pending = PendingSession::new(
        SessionRef {
            tool: SessionTool::Notchling,
            session_id: "abc".to_owned(),
        },
        0,
    );
    assert_eq!(
        pending.after_load(std::slice::from_ref(&draft), 1),
        Pending::Waiting
    );
    assert_eq!(
        pending.after_load(&[draft, real], 2),
        Pending::Found("notchling:abc".to_owned())
    );
}

fn starting(defaults: &AgentDefaults) -> NewSession {
    let mut sheet = trusted_sheet(defaults);
    sheet.pick_folder(0);
    assert!(sheet.start_agent().is_some());
    assert_eq!(sheet.stage, Stage::Starting);
    sheet
}

fn nothing_moved(sheet: &mut NewSession, stage: Stage) {
    let before = (
        sheet.account,
        sheet.folder,
        sheet.folders.clone(),
        sheet.agent.clone(),
        sheet.target.clone(),
        sheet.chrome,
    );
    sheet.pick_account(0);
    sheet.pick_folder(1);
    sheet.add_folder("/h/other");
    sheet.pick_model(1);
    sheet.set_mode(AgentMode::Edits);
    sheet.toggle_network();
    sheet.toggle_chrome();
    sheet.pick_remote(crate::sheets::run_on::Remote::Codex);
    sheet.pick_code(crate::sheets::run_on::Code::Folder);
    sheet.set_path("/typed");
    sheet.set_text("typed");
    assert_eq!(
        before,
        (
            sheet.account,
            sheet.folder,
            sheet.folders.clone(),
            sheet.agent.clone(),
            sheet.target.clone(),
            sheet.chrome
        )
    );
    assert_eq!(sheet.stage, stage);
    assert!(sheet.agent_selected());
}

#[test]
fn no_pick_changes_while_the_agent_session_is_starting() {
    let mut sheet = starting(&picked("local"));
    nothing_moved(&mut sheet, Stage::Starting);
}

#[test]
fn no_pick_changes_while_the_folder_is_being_trusted() {
    let mut sheet = sheet(&picked("local"));
    sheet.pick_folder(0);
    assert!(sheet.trust_agent().is_some());
    nothing_moved(&mut sheet, Stage::Trusting);
}

#[test]
fn a_node_pick_is_ignored_while_starting_and_clears_the_full_confirmation() {
    use crate::cluster::model::ClusterModel;
    use crate::cluster::renders::{status, ME, STANDBY};
    let run_on =
        crate::sheets::run_on::RunOn::from_cluster(&ClusterModel::from_status(&status(), ME));
    let mut sheet = trusted_sheet(&picked("local")).with_run_on(run_on);
    sheet.pick_folder(0);
    sheet.set_mode(AgentMode::Full);
    assert!(sheet.start_agent().is_none());
    assert!(matches!(sheet.stage, Stage::Confirm { .. }));
    sheet.pick_node(STANDBY);
    assert_eq!(sheet.target.node.as_deref(), Some(STANDBY));
    assert_eq!(sheet.stage, Stage::Choosing);
    sheet.pick_node(ME);
    sheet.stage = Stage::Starting;
    sheet.pick_node(STANDBY);
    assert_eq!(sheet.target.node, None);
    assert_eq!(sheet.stage, Stage::Starting);
}

#[test]
fn an_endpoint_name_with_capitals_still_matches_the_default_and_the_pick() {
    let mut list = endpoints();
    list[1].name = "Work".to_owned();
    let make = |defaults: &AgentDefaults| {
        NewSession::new(accounts(&[], &[], &[]), vec!["/h/a".to_owned()], "/h")
            .with_agent(&list, defaults, None)
    };
    let sheet = make(&AgentDefaults {
        endpoint: Some("WORK".to_owned()),
        ..AgentDefaults::default()
    });
    assert_eq!(sheet.accounts[sheet.account.unwrap()].title, "Work");
    let row = sheet.accounts.iter().find(|a| a.title == "Work").unwrap();
    assert_eq!(row.detail, t::chat::sheet_agent_default());
    let sheet = make(&picked("work"));
    assert_eq!(sheet.accounts[sheet.account.unwrap()].title, "Work");
}

#[test]
fn two_drafts_in_the_same_millisecond_have_different_ids() {
    assert_ne!(draft("/h/a", 5).agent.id, draft("/h/a", 5).agent.id);
}
