use super::*;
use crate::bots_build_gates::{Gate0, GithubPreflight, Preflights};
use crate::bots_build_ports::{BuildItem, Publish, PublishAction, PublishRequest};
use crate::bots_publish::RealPublish;
use crate::bots_publish_probe::tests::FakeKeys;
use crate::switches::SwitchFlag;
use notchling_work::bots::issue_policy::IssueRow;
use notchling_work::bots::preflight::Reason;
use notchling_work::bots::publish::APP_LOGIN;
use notchling_work::github::write::AppClient;
use notchling_work::github::write_fake::FakeWrite;

fn filed(r: &Rig, item: &WorkItem) -> u64 {
    let publisher = RealPublish::new(
        r.store.clone(),
        AppClient::new(Arc::new(FakeWrite::new("dtthaison/r"))),
        Arc::new(FakeKeys),
        [
            SwitchFlag::in_memory("bots", "", true),
            SwitchFlag::in_memory("vault", "", true),
        ],
        r._dir.0.clone(),
        Arc::new(|| 10 * HOUR),
    );
    publisher
        .publish(PublishRequest {
            item: BuildItem {
                organization: item.organization.clone(),
                project: item.project.clone(),
                item: item.id.clone(),
                run: None,
            },
            repo: "dtthaison/r".into(),
            state: State::Proposed,
            attempt: 0,
            step: notchling_work::bots::Detail::Publishing,
            ordinal: None,
            action: PublishAction::Issue {
                title: TITLE.into(),
                body: BODY.into(),
            },
        })
        .unwrap()
        .number
        .unwrap()
}

#[test]
fn the_queue_reconciles_a_completed_filing_before_considering_new_items() {
    let r = rig("queue-reconcile", setup());
    let mut item = WorkItem::new("w-filed", "p", "bug", TITLE, 1);
    item.organization = "personal".into();
    item.state = State::WaitingForYou(notchling_work::bots::Ask::Issue);
    r.store.insert_item(&item).unwrap();
    let number = filed(&r, &item);
    assert_eq!(r.store.get_item(&item.id).unwrap().unwrap().issue, None);

    let gh = FakeGitHub::fake();
    gh.transport().ok(
        "repos/dtthaison/r/issues?labels=notchling:queued",
        &json!([{"number": number, "state": "open", "updated_at": T3,
            "labels": [{"name": QUEUED}], "title": TITLE, "body": BODY,
            "user": {"login": notchling_work::bots::publish::APP_LOGIN}}])
        .to_string(),
        None,
    );
    let queue = PlanQueue::new(Arc::new(gh));
    assert_eq!(queue.run(ctx(&r), CancelToken::new()), RecipeOutcome::Pass);
    let items = r.store.list_items(Some("p"), None).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, item.id);
    assert_eq!(items[0].issue, Some(number as i64));
}

fn by_the_app(number: u64) -> Arc<FakeGitHub> {
    let gh = Arc::new(FakeGitHub::fake());
    let t = gh.transport();
    let issue = json!({"number": number, "state": "open", "updated_at": T3,
        "labels": [{"name": QUEUED}, {"name": "bug"}], "title": TITLE, "body": BODY,
        "user": {"login": APP_LOGIN}});
    let one = format!("repos/dtthaison/r/issues/{number}");
    t.ok(&one, &issue.to_string(), None);
    t.ok(
        &format!("{one}/timeline?per_page=100&page=1"),
        &json!([{"event": "labeled", "created_at": T1,
            "label": {"name": QUEUED, "color": "ededed"},
            "actor": {"login": APP_LOGIN, "type": "Bot"}}])
        .to_string(),
        None,
    );
    t.ok("repos/dtthaison/r/pulls?", "[]", None);
    t.ok(
        "graphql",
        &json!({"data": {"repository": {"issue": {"lastEditedAt": null,
            "userContentEdits": {"nodes": [], "pageInfo": {"hasNextPage": false}}}}}})
        .to_string(),
        None,
    );
    t.ok(
        "repos/dtthaison/r/issues?labels=notchling:queued",
        &json!([issue]).to_string(),
        None,
    );
    gh
}

#[test]
fn the_builder_takes_exactly_the_issues_the_queue_takes() {
    let cases = [
        ("neither", false, false, Some(Reason::NotFiled)),
        ("filed-only", true, false, Some(Reason::NotMaintainer)),
        ("policy-only", false, true, Some(Reason::NotFiled)),
        ("both", true, true, None),
    ];
    for (name, by_notchling, by_policy, refused) in cases {
        let r = rig(&format!("same-gate-{name}"), setup());
        let mut asked_for = WorkItem::new("issue-s1", "p", "bug", TITLE, 1);
        asked_for.organization = "personal".into();
        let number = if by_notchling {
            filed(&r, &asked_for)
        } else {
            101
        };
        if by_policy {
            r.store
                .note_issue(&IssueRow {
                    repo: "dtthaison/r".into(),
                    number,
                    organization: "personal".into(),
                    project: "p".into(),
                    title: TITLE.into(),
                    filer: "session:s1".into(),
                    decision: "small".into(),
                    why: "w".into(),
                    created_ms: 1,
                    decided_ms: 1,
                })
                .unwrap();
        }
        let gh = by_the_app(number);
        let queue = PlanQueue::new(gh.clone());
        assert_eq!(queue.run(ctx(&r), CancelToken::new()), RecipeOutcome::Pass);
        let taken = r.store.list_items(Some("p"), None).unwrap();
        assert_eq!(taken.len(), usize::from(refused.is_none()), "{name}");
        let gate = GithubPreflight(gh, r.store.clone());
        asked_for.pinned_sha = Some(text_sha256(TITLE, BODY));
        assert_eq!(
            gate.check(&asked_for, "dtthaison/r", number),
            refused.map_or(Gate0::Ready, Gate0::Refused),
            "{name}"
        );
    }
}
