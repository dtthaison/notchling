use super::*;

#[test]
fn it_reads_select_options_and_skips_the_rest() {
    let list = json!([
        {"id": "model", "name": "Model", "type": "select", "currentValue": "b",
         "options": [{"value": "a", "name": "Alpha"}, {"value": "b"}, {"name": "no value"}]},
        {"id": "flag", "type": "toggle"},
        {"type": "select"},
        {"id": "mode", "type": "select"},
    ]);
    let options = ConfigOption::parse(Some(&list));
    assert_eq!(options.len(), 2);
    assert_eq!(options[0].values.len(), 2);
    assert_eq!(options[0].current_name(), "b", "no name: the value");
    assert_eq!(options[1].name, "mode");
    assert_eq!(options[1].current_name(), "");
    assert!(ConfigOption::parse(None).is_empty());
    assert!(ConfigOption::parse(Some(&json!("x"))).is_empty());
}
