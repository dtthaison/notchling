use super::*;
use serde_json::json;

fn fields(name: &str, target: &str) -> Fields {
    Fields {
        name: name.into(),
        target: target.into(),
        ..Fields::default()
    }
}

fn card() -> Card {
    Card::open(Some("/work/app".into()), vec!["linear-key".into()])
}

#[test]
fn a_command_server_becomes_a_stdio_spec_with_split_arguments() {
    let mut c = card();
    c.place = Where::Repo;
    let mut f = fields("docs", "npx");
    f.args = "-y \"my pkg\" --flag".into();
    let spec = c.spec(&f).unwrap();
    assert_eq!(spec.kind, Kind::Stdio);
    assert_eq!(spec.args, ["-y", "my pkg", "--flag"]);
    assert_eq!(spec.scope, Scope::Project);
}

#[test]
fn an_address_server_takes_headers_from_the_vault_only() {
    let mut c = card();
    c.pick_form(Form::Address);
    c.add_row();
    let mut f = fields("api", "https://example.com/mcp");
    f.keys = vec!["Authorization".into()];
    assert_eq!(c.spec(&f).unwrap_err(), t::chat::mcp_need_vault());
    c.pick_vault(0, "linear-key");
    let spec = c.spec(&f).unwrap();
    assert_eq!(spec.headers[0].vault.as_deref(), Some("linear-key"));
    assert!(spec.headers[0].value.is_none());
    let request = c.add_request(&f).unwrap();
    assert_eq!(request.op, "claude.mcp.add");
    assert_eq!(request.args["project"], json!("/work/app"));
    assert_eq!(request.args["spec"]["kind"], json!("http"));
    assert_eq!(
        request.args["spec"]["headers"][0],
        json!({"key": "Authorization", "vault": "linear-key"})
    );
}

#[test]
fn picking_the_same_vault_entry_twice_clears_it() {
    let mut c = card();
    c.add_row();
    c.pick_vault(0, "linear-key");
    c.pick_vault(0, "linear-key");
    assert_eq!(c.rows[0].vault, None);
}

#[test]
fn missing_pieces_are_named_plainly() {
    let c = card();
    assert_eq!(
        c.spec(&fields("", "npx")).unwrap_err(),
        t::chat::mcp_need_name()
    );
    assert_eq!(
        c.spec(&fields("docs", " ")).unwrap_err(),
        t::chat::mcp_need_command()
    );
    assert!(c.spec(&fields("bad name", "npx")).is_err());
    assert!(!c.ready(&fields("docs", "")));
    assert!(c.ready(&fields("docs", "npx")));
}

#[test]
fn a_typed_secret_in_an_argument_is_refused() {
    let c = card();
    let mut f = fields("docs", "npx");
    f.args = "--token sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789".into();
    assert!(c.spec(&f).is_err());
}

#[test]
fn without_a_project_only_all_my_projects_is_offered() {
    let mut c = Card::open(None, Vec::new());
    assert_eq!(c.places(), [Where::AllProjects]);
    c.pick_place(Where::Repo);
    assert_eq!(c.place, Where::AllProjects);
    assert!(c.preset_request("notion").args.get("project").is_none());
    assert_eq!(
        card().preset_request("notion").args,
        json!({"preset": "notion", "scope": "local", "project": "/work/app"})
    );
}

#[test]
fn an_added_oauth_server_moves_to_sign_in_and_polls_to_the_end() {
    let mut c = card();
    assert!(c.begin());
    assert!(!c.begin());
    c.added("notion", &json!({"added": true, "signIn": true}));
    assert_eq!(c.step, Step::SignIn("notion".into(), Signin::Waiting));
    assert!(c.status().unwrap().contains("Waiting for sign-in…"));
    let waiting = Ok(json!({"logins": [{"name": "notion", "state": "waiting"}]}));
    assert!(c.polled(&waiting));
    let done = Ok(json!({"logins": [{"name": "notion", "state": "signed_in"}]}));
    assert!(!c.polled(&done));
    assert_eq!(c.status().as_deref(), Some("Signed in"));
    let failed =
        Ok(json!({"logins": [{"name": "notion", "state": "failed", "reason": "Timed out"}]}));
    c.polled(&failed);
    assert_eq!(c.status().as_deref(), Some("Failed: Timed out"));
    assert!(c.problem());
}

#[test]
fn a_server_without_sign_in_ends_at_added_and_a_refusal_returns_to_the_form() {
    let mut c = card();
    c.begin();
    c.added("docs", &json!({"added": true, "signIn": false}));
    assert_eq!(c.step, Step::Added("docs".into()));
    let mut c = card();
    c.begin();
    c.failed("nope".into());
    assert_eq!(c.step, Step::Form);
    assert_eq!(c.error.as_deref(), Some("nope"));
}

#[test]
fn a_poll_error_ends_the_wait_with_its_reason() {
    let mut c = Card::signing_in(None, "notion");
    assert!(!c.polled(&Err("gone".into())));
    assert_eq!(
        c.step,
        Step::SignIn("notion".into(), Signin::Failed("gone".into()))
    );
}

#[test]
fn the_presets_come_from_the_engine_table() {
    let list = presets();
    assert_eq!(list.len(), PRESETS.len());
    assert!(list
        .iter()
        .all(|(_, title, url)| !title.is_empty() && url.starts_with("https://")));
    assert_eq!(list[0].1, "Notion");
}

#[test]
fn vault_names_are_read_from_entries() {
    let reply = json!({"entries": [{"name": "a"}, {"name": "b"}, {"x": 1}]});
    assert_eq!(vault_names(&reply), ["a", "b"]);
}
