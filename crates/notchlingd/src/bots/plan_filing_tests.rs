use super::*;

#[test]
fn the_queue_reconciles_a_completed_filing_before_considering_new_items() {
    use crate::bots_build_ports::{BuildItem, Publish, PublishAction, PublishRequest};
    use crate::bots_publish::RealPublish;
    use crate::bots_publish_probe::tests::FakeKeys;
    use crate::switches::SwitchFlag;
    use notchling_engine::github::write::AppClient;
    use notchling_engine::github::write_fake::FakeWrite;

    let r = rig("queue-reconcile", setup());
    let mut item = WorkItem::new("w-filed", "p", "bug", TITLE, 1);
    item.organization = "personal".into();
    item.state = State::WaitingForYou(notchling_engine::bots::Ask::Issue);
    r.store.insert_item(&item).unwrap();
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
    let number = publisher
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
            step: notchling_engine::bots::Detail::Publishing,
            ordinal: None,
            action: PublishAction::Issue {
                title: TITLE.into(),
                body: BODY.into(),
            },
        })
        .unwrap()
        .number
        .unwrap();
    assert_eq!(r.store.get_item(&item.id).unwrap().unwrap().issue, None);

    let gh = FakeGitHub::fake();
    gh.transport().ok(
        "repos/dtthaison/r/issues?labels=notchling:queued",
        &json!([{"number": number, "state": "open", "updated_at": T3,
            "labels": [{"name": QUEUED}], "title": TITLE, "body": BODY,
            "user": {"login": notchling_engine::bots::publish::APP_LOGIN}}])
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
