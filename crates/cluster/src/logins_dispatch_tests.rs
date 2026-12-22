use crate::id::Tool as ClusterTool;
use crate::testkit::versions;
use crate::versions::{compat, Compat, Purpose};
use notchling_engine::versions::Tool as LoginTool;

fn with(node: &mut crate::Versions, tool: LoginTool, v: Option<bool>) {
    match v {
        Some(v) => node.logins.insert(tool, v),
        None => node.logins.remove(&tool),
    };
}

#[test]
fn dispatch_refuses_signed_out_tool() {
    let mac = versions("macos");
    let mut node = versions("macos");
    with(&mut node, LoginTool::Agy, Some(false));
    assert_eq!(
        compat(&mac, &node, "m1", Purpose::Dispatch(ClusterTool::Agy)),
        Compat::Refuse("Antigravity isn't signed in on m1".to_string())
    );
    with(&mut node, LoginTool::Codex, Some(false));
    assert_eq!(
        compat(&mac, &node, "m1", Purpose::Dispatch(ClusterTool::Codex)),
        Compat::Refuse("Codex isn't signed in on m1".to_string())
    );
}

#[test]
fn an_unknown_or_signed_in_login_keeps_todays_behaviour() {
    let mac = versions("macos");
    let mut node = versions("macos");
    for state in [None, Some(true)] {
        with(&mut node, LoginTool::Agy, state);
        assert_eq!(
            compat(&mac, &node, "m1", Purpose::Dispatch(ClusterTool::Agy)),
            Compat::Ok
        );
    }
    with(&mut node, LoginTool::Codex, Some(false));
    assert_eq!(
        compat(&mac, &node, "m1", Purpose::Dispatch(ClusterTool::Agy)),
        Compat::Ok
    );
    assert_eq!(
        compat(&mac, &node, "m1", Purpose::Link),
        Compat::Ok,
        "a signed-out tool never stops the link"
    );
}
