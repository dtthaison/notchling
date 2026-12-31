use super::*;
use notchling_engine::delegate::plan_use::Plans;

pub(super) fn on_active() -> Seat {
    Seat::Active {
        id: None,
        email: "a@example.com".into(),
    }
}

fn with_plans(root: &Path) -> Deps {
    let quota = std::sync::Arc::new(crate::delegate_quota_cli::SocketQuota {
        home: root.join("home"),
        socket: root.join("no.sock"),
        codex_scope: String::new(),
    });
    let mut deps = deps_in(root);
    deps.plans = Some(Plans::of(quota));
    deps
}

fn logged_on(deps: &Deps) -> Option<&str> {
    deps.plans.as_ref()?.account.as_deref()
}

#[test]
fn a_job_on_the_active_login_is_logged_with_that_account() {
    let root = scratch("active-logged");
    let home = root.join("home");
    let places = Places {
        real_home: &home,
        agy_dir: &home,
        cargo_home: None,
    };
    let reply = std::cell::RefCell::new(json!({"active": true, "email": "a@example.com"}));
    let mut call = |_: &str, _: Value| -> Result<Value, Failure> { Ok(reply.borrow().clone()) };
    let named = job("a@example.com");
    let mut deps = with_plans(&root);
    prepare_seat(&mut call, &mut deps, &named, &places).unwrap();
    assert_eq!(logged_on(&deps), None, "a daemon that names no account");
    reply.borrow_mut()["id"] = json!("acct-a");
    let seat = prepare_seat(&mut call, &mut deps, &named, &places).unwrap();
    assert_eq!(logged_on(&deps), Some("acct-a"));

    let quota = std::sync::Arc::new(crate::delegate_quota_cli::SocketQuota {
        home: home.clone(),
        socket: root.join("no.sock"),
        codex_scope: String::new(),
    });
    let seen: notchling_engine::delegate::deps::OutcomeSeen = std::sync::Arc::new(|_| {});
    let again = rerun_deps(with_plans(&root), quota, seen, &seat, &places).unwrap();
    assert_eq!(logged_on(&again), Some("acct-a"), "a job that moved there");
    let _ = std::fs::remove_dir_all(&root);
}
