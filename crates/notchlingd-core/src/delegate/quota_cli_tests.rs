use super::*;

#[test]
fn the_pool_question_names_the_folder_of_the_account_that_asks() {
    let asked = pool_query(&|name| {
        (name == crate::delegate_claude_cli::CONFIG_DIR).then(|| "lanes/b".to_string())
    });
    assert_eq!(asked, json!({"pool": true, "config_dir": "lanes/b"}));
    assert_eq!(pool_query(&|_| None), json!({"pool": true}));
}
