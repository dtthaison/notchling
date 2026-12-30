use super::*;

const ACCT_ACME: &str = "acct-1111111111111111";
const ACCT_GLOBEX: &str = "acct-2222222222222222";
const LINE: &str = "fix the failing test";

fn work_a() -> String {
    format!("{}work/a", '/')
}

fn codex_args(folder: &str, account: &str) -> Value {
    json!({
        "folder": folder,
        "tool": "codex",
        "message": LINE,
        "account": account,
    })
}

#[test]
fn codex_start_with_same_org_account_shows_masked_label_and_passes_account() {
    let r = rig("codex-acct-ok");
    let folder = work_a();
    let reply = r
        .call(ops::SESSION_START, codex_args(&folder, ACCT_ACME))
        .unwrap();
    let facts = reply["request"]["facts"].as_array().unwrap();
    let shown = facts
        .iter()
        .find(|f| f["line"] == "consent-session-account")
        .expect("card must name the account");
    let label = shown["args"]["account"].as_str().unwrap();
    assert_eq!(label, "b***@acme.invalid");
    assert!(!reply.to_string().contains("bob.secret@acme.invalid"));
    assert_eq!(reply["request"]["change"]["account"], ACCT_ACME);

    let id = r.card_of(&reply);
    let row = r.allow(&id, "mac");
    assert_eq!(row.state.as_str(), "applied");
    let calls = r.calls.lock().unwrap().clone();
    let start_call = calls
        .iter()
        .find(|(op, a)| op == ops::CODEX_SEND && a["wait"] == json!(true))
        .expect("codex.send wait call");
    assert_eq!(start_call.1["account"], ACCT_ACME);
}

#[test]
fn codex_start_with_other_org_account_is_refused_before_a_card_opens() {
    let r = rig("codex-acct-other");
    let folder = work_a();
    let err = r
        .call(ops::SESSION_START, codex_args(&folder, ACCT_GLOBEX))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Forbidden);
    assert_eq!(reason(&err), "other_organization");
    assert!(!err.message.contains("c***@globex.invalid"));
    assert!(!err.message.contains("carol"));
    assert_eq!(r.cards(), 0);

    let mut dry = codex_args(&folder, ACCT_GLOBEX);
    dry["dryRun"] = json!(true);
    let err = r.call(ops::SESSION_START, dry).unwrap_err();
    assert_eq!(reason(&err), "other_organization");
    assert_eq!(r.cards(), 0);
}

#[test]
fn non_codex_tools_refuse_account_on_start_and_key_hash_covers_account() {
    let r = rig("codex-acct-key");
    let folder = work_a();
    for tool in ["claude", "agy", "agent"] {
        let mut args =
            json!({"folder": folder, "tool": tool, "message": LINE, "account": ACCT_ACME});
        if tool == "agent" {
            args["endpoint"] = json!("gpu");
            args["model"] = json!("qwen3");
        }
        let err = r.call(ops::SESSION_START, args).unwrap_err();
        assert_eq!(err.code, ErrorCode::BadRequest, "{tool}");
        assert_eq!(reason(&err), "usage", "{tool}");
        assert_eq!(r.cards(), 0, "{tool}");
    }

    let mut keyed = codex_args(&folder, ACCT_ACME);
    keyed["consent"] = json!({"key": "k-acct"});
    r.call(ops::SESSION_START, keyed).unwrap();

    let mut different =
        json!({"folder": folder, "tool": "codex", "message": LINE, "consent": {"key": "k-acct"}});
    let err = r.call(ops::SESSION_START, different.clone()).unwrap_err();
    assert_eq!(reason(&err), "key_reused");

    different["account"] = json!("acct-3333333333333333");
    let err = r.call(ops::SESSION_START, different).unwrap_err();
    assert_eq!(reason(&err), "key_reused");
}

#[test]
fn a_key_from_before_accounts_still_finds_its_card() {
    use sha2::{Digest, Sha256};
    let args = json!({"message": LINE, "model": "gpt-6.1", "account": null});
    let before = r#"["codex","work",["fix the failing test","gpt-6.1",null,null,null,null]]"#;
    let old = format!("{:x}", Sha256::digest(before.as_bytes()));
    let asked = |args: &Value| SessionAsks::asked_hash(&json!("codex"), "work", args);
    assert_eq!(asked(&args), old);
    let other = |account: &str| {
        let mut args = args.clone();
        args["account"] = json!(account);
        asked(&args)
    };
    assert_ne!(other(ACCT_ACME), old);
    assert_ne!(other(ACCT_ACME), other(ACCT_GLOBEX));
}
