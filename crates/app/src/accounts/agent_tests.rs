use super::*;
use serde_json::json;

fn listed() -> Value {
    json!({"endpoints": [
        {
            "name": "zeta",
            "preset": "custom",
            "url": "https://zeta.example.com/v1",
            "host": "zeta.example.com",
            "keyless": true,
            "entry": null,
            "owned": false,
            "models": [],
            "probe": null,
            "updated": 5
        },
        {
            "name": "deepseek",
            "preset": "deepseek",
            "url": "https://api.deepseek.com/v1",
            "host": "api.deepseek.com",
            "keyless": false,
            "entry": "agent-deepseek",
            "owned": true,
            "models": ["a", "b", "c", "d", "e", "f"],
            "probe": {
                "ok": true,
                "reachable": true,
                "model": "deepseek-chat",
                "tools": "native",
                "context": 131072,
                "at": 9
            },
            "updated": 7
        }
    ]})
}

#[test]
fn endpoints_parse_in_name_order_with_their_fields() {
    let list = parse_endpoints(&listed());
    assert_eq!(
        list.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
        ["deepseek", "zeta"]
    );
    let first = &list[0];
    assert_eq!(first.entry.as_deref(), Some("agent-deepseek"));
    assert!(first.owned && !first.keyless);
    assert_eq!(first.models.len(), 6);
    let probe = first.probe.as_ref().expect("a probe");
    assert!(probe.ok);
    assert_eq!(probe.context, Some(131072));
    assert_eq!(probe.tools.as_deref(), Some("native"));
    assert!(list[1].probe.is_none() && list[1].entry.is_none());
}

#[test]
fn a_reply_without_endpoints_or_names_gives_nothing() {
    assert!(parse_endpoints(&json!({})).is_empty());
    assert!(parse_endpoints(&json!({"endpoints": [{"url": "x"}, 3]})).is_empty());
}

#[test]
fn a_saved_reply_carries_the_probe_and_whether_it_was_new() {
    let reply = json!({
        "saved": true,
        "created": true,
        "endpoint": {"name": "lab", "preset": "ollama", "url": "http://localhost:11434/v1"},
        "probe": {"ok": false, "reachable": false, "error": "connection refused"},
        "models": []
    });
    let saved = parse_saved(&reply).expect("saved");
    assert!(saved.created);
    let probe = saved.endpoint.probe.expect("the reply's probe");
    assert!(!probe.ok);
    assert_eq!(probe.error.as_deref(), Some("connection refused"));
    assert!(parse_saved(&json!({"saved": true})).is_none());
}

#[test]
fn rows_say_what_each_endpoint_is() {
    let list = parse_endpoints(&listed());
    let rows = rows(&list, None);
    assert_eq!(rows[0].name, "deepseek");
    assert_eq!(rows[0].address, "https://api.deepseek.com/v1");
    assert_eq!(rows[0].vault, "Vault entry agent-deepseek");
    assert_eq!(rows[0].status, Status::Ok);
    assert_eq!(
        rows[0].check,
        "Reachable · Tools native · Context 131k · Model deepseek-chat"
    );
    assert_eq!(rows[0].models, "Models: a, b, c, d and 2 more");
    assert_eq!(rows[1].vault, "No key");
    assert_eq!(rows[1].status, Status::Untested);
    assert_eq!(rows[1].check, "Not tested yet");
    assert_eq!(rows[1].models, "No models listed yet");
}

#[test]
fn a_failed_probe_shows_its_reason_and_a_testing_row_says_so() {
    let mut list = parse_endpoints(&listed());
    list[0].probe = Some(Probe {
        ok: false,
        reachable: false,
        model: None,
        tools: None,
        context: None,
        error: Some("401 unauthorized".into()),
        at: 1,
    });
    let shown = rows(&list, None);
    assert_eq!(shown[0].status, Status::Failed);
    assert_eq!(shown[0].check, "Check failed. 401 unauthorized");
    let busy = rows(&list, Some("deepseek"));
    assert!(busy[0].testing && !busy[1].testing);
    assert_eq!(busy[0].check, "Testing…");
    assert_eq!(busy[0].status, Status::Failed);
}

#[test]
fn context_sizes_read_short() {
    assert_eq!(context_size(512), "512");
    assert_eq!(context_size(8192), "8k");
    assert_eq!(context_size(128_000), "128k");
    assert_eq!(context_size(1_000_000), "1M");
    assert_eq!(context_size(1_200_000), "1.2M");
}

#[test]
fn presets_match_the_agent_crate() {
    let ours: Vec<(&str, &str, bool)> =
        PRESETS.iter().map(|p| (p.name, p.url, p.keyless)).collect();
    let theirs: Vec<(&str, &str, bool)> = notchling_agent::endpoints::PRESETS
        .iter()
        .map(|p| (p.name, p.url, p.keyless))
        .collect();
    assert_eq!(ours, theirs);
}

#[test]
fn name_rules_match_the_agent_crate() {
    for name in [
        "a",
        "my-end.point_2",
        "9lives",
        "-x",
        "has space",
        "local",
        "LOCAL",
        "",
    ] {
        let mut form = Form::add(&[]);
        form.name = name.into();
        let ours = !matches!(form.problem(), Some(p) if p == t::accounts::agent_need_name()
            || p == t::accounts::agent_name_chars()
            || p == t::accounts::agent_name_reserved());
        let theirs = notchling_agent::endpoints::check_name(name).is_ok();
        assert_eq!(ours, theirs, "{name:?}");
    }
}

fn filled() -> Form {
    let mut form = Form::add(&[]);
    form.set_text(Field::Name, "lab");
    form
}

#[test]
fn a_new_form_starts_on_the_first_preset_with_its_address() {
    let form = Form::add(&[]);
    assert_eq!(form.preset, "ollama");
    assert_eq!(form.url, "http://localhost:11434/v1");
    assert_eq!(form.source, Source::None);
    assert_eq!(form.sources(), [Source::None, Source::Key, Source::Entry]);
    assert!(form.problem().is_some());
}

#[test]
fn a_keyless_preset_saves_with_a_name_alone() {
    let form = filled();
    assert_eq!(form.problem(), None);
    assert!(form.can_save());
    assert_eq!(
        form.args(),
        json!({"name": "lab", "preset": "ollama", "url": "http://localhost:11434/v1"})
    );
}

#[test]
fn choosing_a_preset_fills_the_address_unless_it_was_typed() {
    let mut form = filled();
    assert!(form.set_preset("openrouter"));
    assert_eq!(form.url, "https://openrouter.ai/api/v1");
    assert_eq!(form.source, Source::Key);
    form.set_text(Field::Url, "https://mine.example.com/v1");
    form.set_preset("deepseek");
    assert_eq!(form.url, "https://mine.example.com/v1");
    assert!(form.set_preset("custom"));
    assert!(!form.set_preset("nope"));
    assert_eq!(form.preset, "custom");
}

#[test]
fn a_chosen_key_source_survives_a_preset_change() {
    let mut form = filled();
    form.set_source(Source::Entry);
    form.set_preset("openrouter");
    assert_eq!(form.source, Source::Entry);
    form.set_preset("ollama");
    assert_eq!(form.source, Source::Entry);
}

#[test]
fn a_key_goes_in_the_args_only_as_key() {
    let mut form = filled();
    form.set_preset("openrouter");
    assert_eq!(
        form.problem().as_deref(),
        Some(t::accounts::agent_need_key())
    );
    form.set_text(Field::Key, "  sk-test-123  ");
    assert!(form.can_save());
    let args = form.args();
    assert_eq!(args["key"], "sk-test-123");
    assert!(args.get("vaultEntry").is_none());
    assert_eq!(args["preset"], "openrouter");
}

#[test]
fn a_vault_entry_goes_in_the_args_without_a_key() {
    let mut form = filled();
    form.set_preset("deepseek");
    form.set_source(Source::Entry);
    assert_eq!(
        form.problem().as_deref(),
        Some(t::accounts::agent_need_entry())
    );
    form.set_text(Field::Entry, "my deepseek");
    assert_eq!(
        form.problem().as_deref(),
        Some(t::accounts::agent_name_chars())
    );
    form.set_text(Field::Entry, "my-deepseek");
    form.set_text(Field::Key, "typed-before-switching");
    let args = form.args();
    assert_eq!(args["vaultEntry"], "my-deepseek");
    assert!(args.get("key").is_none());
}

#[test]
fn names_are_checked_like_the_daemon_checks_them() {
    let taken = parse_endpoints(&listed());
    let mut form = Form::add(&taken);
    let long = "x".repeat(57);
    let cases = [
        ("", t::accounts::agent_need_name().to_owned()),
        ("1abc", t::accounts::agent_name_chars().to_owned()),
        ("a b", t::accounts::agent_name_chars().to_owned()),
        ("Local", t::accounts::agent_name_reserved().to_owned()),
        ("DeepSeek", t::accounts::agent_name_taken().to_owned()),
        (long.as_str(), t::accounts::agent_name_long("56")),
    ];
    for (name, expected) in cases {
        form.set_text(Field::Name, name);
        assert_eq!(form.problem(), Some(expected), "{name:?}");
    }
    form.set_text(Field::Name, "fine-name.2");
    assert_eq!(form.problem(), None);
}

#[test]
fn addresses_must_be_web_addresses() {
    let mut form = filled();
    for (url, ok) in [
        ("", false),
        ("localhost:11434", false),
        ("ftp://host/v1", false),
        ("https://", false),
        ("http://", false),
        ("https://exa mple.com", false),
        ("http://localhost:11434/v1", true),
        ("https://api.example.com", true),
    ] {
        form.set_text(Field::Url, url);
        assert_eq!(form.problem().is_none(), ok, "{url:?}");
    }
}

#[test]
fn the_custom_preset_needs_an_address() {
    let mut form = filled();
    form.set_preset("custom");
    form.set_text(Field::Url, "");
    assert_eq!(
        form.problem().as_deref(),
        Some(t::accounts::agent_need_url())
    );
}

#[test]
fn editing_keeps_the_name_and_offers_to_keep_the_key() {
    let list = parse_endpoints(&listed());
    let mut form = Form::edit(&list[0]);
    assert_eq!(form.mode, Mode::Edit);
    assert_eq!(form.source, Source::Keep);
    assert_eq!(form.sources(), [Source::Keep, Source::Key, Source::Entry]);
    assert!(!form.shows(Field::Name));
    assert_eq!(form.problem(), None);
    let args = form.args();
    assert_eq!(args["name"], "deepseek");
    assert!(args.get("key").is_none() && args.get("vaultEntry").is_none());
    assert!(form.set_source(Source::Key));
    assert!(!form.set_source(Source::None));
    form.set_text(Field::Key, "new-key");
    assert_eq!(form.args()["key"], "new-key");
}

#[test]
fn editing_an_endpoint_without_a_key_offers_no_key() {
    let list = parse_endpoints(&listed());
    let form = Form::edit(&list[1]);
    assert_eq!(form.source, Source::None);
    assert_eq!(form.sources(), [Source::None, Source::Key, Source::Entry]);
    assert_eq!(form.preset, "custom");
}

#[test]
fn an_edit_may_keep_a_name_the_list_already_has() {
    let list = parse_endpoints(&listed());
    let form = Form::edit(&list[0]);
    assert!(form.taken.is_empty());
    assert!(form.can_save());
}

#[test]
fn only_the_fields_in_use_are_shown_and_tab_walks_them() {
    let mut form = filled();
    assert_eq!(form.visible(), [Field::Name, Field::Url]);
    form.set_source(Source::Key);
    assert_eq!(form.visible(), [Field::Name, Field::Url, Field::Key]);
    form.focus = Field::Name;
    form.focus_next();
    form.focus_next();
    assert_eq!(form.focus, Field::Key);
    form.focus_next();
    assert_eq!(form.focus, Field::Name);
    form.focus_previous();
    assert_eq!(form.focus, Field::Key);
    form.focus_previous();
    assert_eq!(form.focus, Field::Url);
}

#[test]
fn leaving_the_key_source_wipes_the_typed_key() {
    let mut form = filled();
    form.set_source(Source::Key);
    form.set_text(Field::Key, "sk-typed");
    assert!(form.set_source(Source::Entry));
    assert!(form.key.is_empty());
    assert!(form.set_source(Source::Key));
    assert!(form.key.is_empty());
}

#[test]
fn a_saved_form_cannot_be_saved_again_and_its_key_can_be_wiped() {
    let mut form = filled();
    form.set_source(Source::Key);
    form.set_text(Field::Key, "secret-value");
    form.result = parse_saved(&json!({
        "endpoint": {"name": "lab", "url": "http://localhost:11434/v1"},
        "created": true
    }));
    assert!(!form.can_save());
    form.wipe_key();
    assert!(form.key.is_empty());
}

#[test]
fn the_debug_text_never_holds_the_key() {
    let mut form = filled();
    form.set_source(Source::Key);
    form.set_text(Field::Key, "sk-very-secret");
    let shown = format!("{form:?}");
    assert!(!shown.contains("sk-very-secret"));
    assert!(shown.contains("hidden"));
}

#[test]
fn editing_a_field_clears_the_old_error_and_reports_a_change() {
    let mut form = filled();
    form.error = Some("old".into());
    assert!(!form.set_text(Field::Name, "lab"));
    assert_eq!(form.error.as_deref(), Some("old"));
    assert!(form.set_text(Field::Name, "lab2"));
    assert_eq!(form.error, None);
}
