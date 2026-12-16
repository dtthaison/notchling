use super::*;

#[test]
fn reaches_asks_github_about_the_repository_and_refuses_one_it_does_not_know() {
    let r = rig("gh-reaches-ghost");
    linked(&r);
    let e = r
        .ops
        .reaches("personal", &Repo::parse("octo/ghost").unwrap())
        .unwrap_err();
    assert_eq!(reason(&e), Some("not_reachable"));
    let calls = r.gh.calls.lock().unwrap().clone();
    let last = calls.last().unwrap();
    assert_eq!(last.1, "/repos/octo/ghost/installation");
    assert_eq!(last.2, JWT);
}

#[test]
fn reaches_refuses_a_suspended_installation() {
    let r = rig("gh-reaches-suspended");
    linked(&r);
    suspend(&r);
    let e = r
        .ops
        .reaches("personal", &Repo::parse("octo/alpha").unwrap())
        .unwrap_err();
    assert_eq!(reason(&e), Some("not_reachable"));
}

#[test]
fn grants_are_not_ok_when_every_installation_is_suspended() {
    let r = rig("gh-grants-suspended");
    linked(&r);
    *r.gh.permissions.lock().unwrap() = json!({"metadata": "read", "issues": "write",
        "contents": "read", "pull_requests": "write", "checks": "write", "statuses": "write"});
    r.call(ops::GITHUB_APP_CHECK, json!({})).unwrap();
    let before = r
        .ops
        .call(&caller(Tier::Agent), ops::GITHUB_GRANTS, &json!({}))
        .unwrap();
    assert!(before["features"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["ok"] == true));
    suspend(&r);
    r.call(ops::GITHUB_APP_CHECK, json!({})).unwrap();
    let after = r
        .ops
        .call(&caller(Tier::Agent), ops::GITHUB_GRANTS, &json!({}))
        .unwrap();
    assert!(after["features"]
        .as_array()
        .unwrap()
        .iter()
        .all(|f| f["ok"] == false));
}

#[test]
fn repos_and_grants_stay_inside_the_callers_organization() {
    let r = rig("gh-scope");
    linked(&r);
    r.ops.bind_scope(Arc::new(|c: &Caller| {
        (c.tier == Tier::Agent).then(|| "work".to_string())
    }));
    let calls_before = r.gh.calls.lock().unwrap().len();
    for op in [ops::GITHUB_REPOS, ops::GITHUB_GRANTS] {
        let e = r
            .ops
            .call(&caller(Tier::Agent), op, &json!({"org": "personal"}))
            .unwrap_err();
        assert_eq!(reason(&e), Some("no_organization"), "{op}");
    }
    assert_eq!(r.gh.calls.lock().unwrap().len(), calls_before);
    let own = r
        .ops
        .call(&caller(Tier::Agent), ops::GITHUB_REPOS, &json!({}))
        .unwrap_err();
    assert!(own.message.contains("work"));
}

#[test]
fn a_caller_without_an_organization_is_refused_below_app_tier() {
    let r = rig("gh-no-org");
    linked(&r);
    r.ops.bind_scope(Arc::new(|_: &Caller| None));
    let calls_before = r.gh.calls.lock().unwrap().len();
    for op in [
        ops::GITHUB_REPOS,
        ops::GITHUB_GRANTS,
        ops::GITHUB_APP_GET,
        ops::GITHUB_PERMISSIONS,
        ops::GITHUB_APP_CHECK,
    ] {
        for args in [
            json!({}),
            json!({"org": "personal"}),
            json!({"org": "other"}),
        ] {
            let e = r.ops.call(&caller(Tier::Agent), op, &args).unwrap_err();
            assert_eq!(reason(&e), Some("no_organization"), "{op} {args}");
        }
    }
    assert_eq!(r.gh.calls.lock().unwrap().len(), calls_before);
    assert!(r
        .ops
        .call(&caller(Tier::App), ops::GITHUB_APP_GET, &json!({}))
        .is_ok());
}

#[test]
fn app_get_permissions_and_check_stay_inside_the_callers_organization() {
    let r = rig("gh-scope-reads");
    linked(&r);
    r.ops.bind_scope(Arc::new(|c: &Caller| {
        (c.tier == Tier::Agent).then(|| PERSONAL_ID.to_string())
    }));
    for op in [
        ops::GITHUB_APP_GET,
        ops::GITHUB_PERMISSIONS,
        ops::GITHUB_APP_CHECK,
    ] {
        let e = r
            .ops
            .call(&caller(Tier::Agent), op, &json!({"org": "work"}))
            .unwrap_err();
        assert_eq!(reason(&e), Some("no_organization"), "{op}");
    }
    let own = r
        .ops
        .call(&caller(Tier::Agent), ops::GITHUB_APP_GET, &json!({}))
        .unwrap();
    assert_eq!(own["org"], PERSONAL_ID);
    assert!(own["app"].is_object());
}

fn many(count: u64) -> Vec<notchling_engine::github::manifest::Installation> {
    (0..count)
        .map(|id| notchling_engine::github::manifest::Installation {
            id: 1000 + id,
            account: format!("account-with-a-long-name-{id}"),
            account_kind: None,
            all_repos: false,
            permissions: json!({"metadata": "read"}),
            suspended: false,
        })
        .collect()
}

#[test]
fn a_five_hundred_installation_grants_reply_pages_and_every_page_fits() {
    let r = rig("gh-grants-big");
    linked(&r);
    notchling_engine::github::installs::refresh(
        &r.ops.data_dir,
        PERSONAL_ID,
        &many(500),
        &notchling_engine::github::needs::ALL,
        1,
    )
    .unwrap();
    let mut cursor = 0;
    let mut seen = 0;
    loop {
        let reply = r
            .ops
            .call(
                &caller(Tier::Agent),
                ops::GITHUB_GRANTS,
                &json!({"cursor": cursor}),
            )
            .unwrap();
        assert!(reply.to_string().len() < 512 * 1024);
        assert_eq!(reply["total"], 500);
        seen += reply["features"][0]["installations"]
            .as_array()
            .unwrap()
            .len();
        match reply["next"].as_u64() {
            Some(next) => cursor = next,
            None => break,
        }
    }
    assert_eq!(seen, 500);
    let all = r
        .ops
        .call(
            &caller(Tier::Agent),
            ops::GITHUB_GRANTS,
            &json!({"limit": 1000}),
        )
        .unwrap();
    assert!(
        all["features"][0]["installations"]
            .as_array()
            .unwrap()
            .len()
            <= 100
    );
    assert!(all.to_string().len() < 1 << 20);
}
