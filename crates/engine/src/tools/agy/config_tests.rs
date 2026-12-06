use super::*;

#[test]
fn commands_read_their_hint() {
    let list = json!([{"name": "goal", "description": "d", "input": {"hint": "<goal>"}}, {"description": "x"}]);
    let c = AgyCommand::parse(Some(&list));
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].argument_hint.as_deref(), Some("<goal>"));
}
