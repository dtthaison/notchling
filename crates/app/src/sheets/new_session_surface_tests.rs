use notchling_engine::contract::{Capability, Kind, Registry, Tool};

use super::new_session::{accounts, Section};
use crate::accounts::renders::{snapshot, Shown};

#[test]
fn the_new_session_sheet_has_a_section_for_each_tool_the_contract_says_it_can_start() {
    let snap = snapshot(Shown::Claude);
    let choices = accounts(&[], &[], &snap.providers.providers);
    let registry = Registry::standard();
    for tool in Tool::PROVIDERS {
        let native = registry.support(tool, Capability::SessionNewApp).kind() == Kind::Native;
        let shown = choices.iter().any(|c| c.section.contract() == tool);
        assert_eq!(native, shown, "{}", tool.name());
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
