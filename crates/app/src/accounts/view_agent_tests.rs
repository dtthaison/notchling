use super::*;

#[test]
fn only_the_sheet_offers_new_session() {
    assert!(card_offers_new_session(true));
    assert!(!card_offers_new_session(false));
}

#[test]
fn new_session_event_names_the_endpoint() {
    let event = AgentEvent::NewSession("deepseek".into());
    assert_eq!(event, AgentEvent::NewSession("deepseek".to_owned()));
    assert_ne!(event, AgentEvent::Test("deepseek".to_owned()));
    let made = NewSessionFor {
        endpoint: "deepseek".into(),
    };
    assert_eq!(made.endpoint, "deepseek");
}
