use notchling_engine::contract::{Capability, Kind, Registry, Tool};

use super::new_session::{accounts, Pick, Section};
use super::new_session_agent::endpoint_choices;
use crate::accounts::agent::Endpoint;
use crate::accounts::renders::{snapshot, Shown};

fn agent_endpoint() -> Endpoint {
    Endpoint {
        name: "local".to_owned(),
        preset: "custom".to_owned(),
        url: "http://local.test/v1".to_owned(),
        host: "local.test".to_owned(),
        keyless: true,
        entry: None,
        owned: false,
        models: vec!["qwen".to_owned()],
        probe: None,
        updated: 1,
    }
}

#[test]
fn the_new_session_sheet_has_a_section_for_each_tool_the_contract_says_it_can_start() {
    let snap = snapshot(Shown::Claude);
    let mut choices = accounts(&[], &[], &snap.providers.providers);
    choices.extend(endpoint_choices(&[agent_endpoint()], None));
    let registry = Registry::standard();
    for tool in Tool::PROVIDERS {
        let native = registry.support(tool, Capability::SessionNewApp).kind() == Kind::Native;
        let shown = choices.iter().any(|c| c.section.contract() == tool);
        assert_eq!(native, shown, "{}", tool.name());
    }
}

#[test]
fn notchling_agent_choice_starts_the_selected_endpoint() {
    let choices = endpoint_choices(&[agent_endpoint()], Some("local"));
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0].section, Section::Notchling);
    assert_eq!(
        choices[0].pick,
        Pick::Agent {
            endpoint: "local".to_owned(),
            models: vec!["qwen".to_owned()],
            preferred: None,
        }
    );
}

#[test]
fn every_section_of_the_sheet_is_a_tool_the_contract_knows() {
    let registry = Registry::standard();
    for section in Section::ALL {
        assert_eq!(
            registry
                .support(section.contract(), Capability::SessionNewApp)
                .kind(),
            Kind::Native,
            "{}",
            section.title()
        );
    }
}

#[test]
fn each_login_tool_choice_starts_that_tool_with_one_of_its_own_logins() {
    let snap = snapshot(Shown::Claude);
    let choices = accounts(&[], &[], &snap.providers.providers);
    for (section, provider, email) in [
        (Section::Codex, "codex", "me@example.com"),
        (Section::Antigravity, "antigravity", "me@gmail.example"),
    ] {
        let mine: Vec<_> = choices.iter().filter(|c| c.section == section).collect();
        assert!(!mine.is_empty(), "{provider}");
        assert!(mine.iter().any(|c| c.title == email), "{provider}");
        let logins = snap
            .providers
            .providers
            .iter()
            .find(|p| p.id == provider)
            .expect(provider);
        for c in &mine {
            match &c.pick {
                Pick::Tool {
                    provider: p,
                    account,
                    switch,
                    ..
                } => {
                    assert_eq!(p, provider);
                    let login = logins
                        .accounts
                        .iter()
                        .find(|a| &a.id == account)
                        .unwrap_or_else(|| panic!("{provider}: {account}"));
                    assert_eq!(login.email, c.title, "{provider}");
                    assert_eq!(
                        *switch,
                        logins.active_id.as_deref() != Some(account.as_str()),
                        "{provider}: {account}"
                    );
                }
                other => panic!("{provider}: {other:?}"),
            }
        }
        assert!(
            mine.iter()
                .any(|c| matches!(&c.pick, Pick::Tool { switch: false, .. })),
            "{provider}"
        );
    }
}
