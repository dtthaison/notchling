use notchling_engine::contract::{Capability, Kind, Registry, Tool};

use super::new_session::{accounts, NewSession, Pick, Section};
use super::new_session_agent::AgentDefaults;
use crate::accounts::renders::{snapshot, Shown};

#[test]
fn the_new_session_sheet_has_a_section_for_each_tool_the_contract_says_it_can_start() {
    let snap = snapshot(Shown::Agent);
    let sheet = NewSession::new(accounts(&[], &[], &snap.providers.providers), vec![], "/h")
        .with_agent(&snap.endpoints, &AgentDefaults::default(), None);
    let registry = Registry::standard();
    for tool in Tool::PROVIDERS {
        let native = registry.support(tool, Capability::SessionNewApp).kind() == Kind::Native;
        let shown = sheet.accounts.iter().any(|c| c.section.contract() == tool);
        assert_eq!(native, shown, "{}", tool.name());
    }
}

#[test]
fn each_notchling_choice_uses_one_of_its_own_endpoints_and_models() {
    let snap = snapshot(Shown::Agent);
    let folder = "/h/work";
    let mut sheet = NewSession::new(
        accounts(&[], &[], &snap.providers.providers),
        vec![folder.to_owned()],
        "/h",
    )
    .with_agent(&snap.endpoints, &AgentDefaults::default(), None);
    sheet.pick_folder(0);
    sheet.agent.trusted.insert(folder.to_owned());

    let choices = sheet
        .accounts
        .iter()
        .enumerate()
        .filter(|(_, c)| c.section == Section::Notchling);
    assert_eq!(choices.clone().count(), snap.endpoints.len());
    for (i, choice) in choices {
        let Pick::Agent {
            endpoint, models, ..
        } = &choice.pick
        else {
            panic!("{:?}", choice.pick);
        };
        let saved = snap.endpoints.iter().find(|e| &e.name == endpoint).unwrap();
        assert_eq!(choice.title, saved.name);
        assert_eq!(models, &saved.models);
        let mut sheet = sheet.clone();
        sheet.pick_account(i);
        let request = sheet.start();
        if models.is_empty() {
            assert!(request.is_none(), "{endpoint}");
        } else {
            let request = request.expect(endpoint);
            assert_eq!(request.op, "session.new");
            assert_eq!(request.args["tool"], "notchling");
            assert_eq!(request.args["endpoint"], endpoint.as_str());
            let model = request.args["model"].as_str().unwrap();
            assert!(models.iter().any(|m| m == model), "{endpoint}: {model}");
        }
    }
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
