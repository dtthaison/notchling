use super::*;
use crate::bots::proof::ProofV1;
use crate::bots::publish_ledger::Query;
use crate::github::write::{AppClient, WriteTransport};
use crate::github::write_fake::{FakeWrite, FAKE_JWT, FAKE_TOKEN};
use notchling_engine::forge::permission::{Gate, Permission};
use std::sync::Mutex;
use std::time::Duration;
use zeroize::Zeroizing;

const BASE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HEAD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const BRANCH: &str = "agent/7-fix-it";

#[derive(Default)]
struct FakeGit {
    pushed: Mutex<Vec<(String, String)>>,
    broken: std::sync::atomic::AtomicBool,
}

impl Push for FakeGit {
    fn push(
        &self,
        head: &Head<'_>,
        _: &Token,
        _: &dyn Fn() -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        self.pushed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((head.branch.into(), head.sha.into()));
        if self.broken.swap(false, std::sync::atomic::Ordering::SeqCst) {
            return Err(Failure::Failed("git_push"));
        }
        Ok(())
    }
}

struct Rig {
    store: BotStore,
    write: Arc<FakeWrite>,
    app: AppClient,
    git: FakeGit,
    repo: Repo,
    vault: Mutex<Vec<String>>,
}

impl Rig {
    fn new() -> Rig {
        let write = Arc::new(FakeWrite::new("owner/name"));
        let transport: Arc<dyn WriteTransport> = write.clone();
        Rig {
            store: BotStore::in_memory_for_tests(),
            write,
            app: AppClient::new(transport),
            git: FakeGit::default(),
            repo: Repo::parse("owner/name").expect("repo"),
            vault: Mutex::default(),
        }
    }

    fn gated(allowed: Vec<Permission>) -> Rig {
        struct Only(Vec<Permission>);
        impl Gate for Only {
            fn allows(&self, _: &str, permission: Permission) -> bool {
                self.0.contains(&permission)
            }
        }
        let mut rig = Rig::new();
        let transport: Arc<dyn WriteTransport> = rig.write.clone();
        rig.app = AppClient::new(transport).with_gate(Arc::new(Only(allowed)));
        rig
    }

    fn run(&self, index: Option<u32>, action: Action<'_>) -> Result<Row, Failure> {
        let token = |push: bool| {
            let keep = if push {
                Duration::from_secs(600)
            } else {
                Duration::ZERO
            };
            self.app.token::<Failure>(
                &self.repo,
                keep,
                || Ok(Zeroizing::new(FAKE_JWT.to_string())),
                || Ok(()),
            )
        };
        let holds = |text: &str| {
            Ok(self
                .vault
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .any(|v| text.contains(v.as_str())))
        };
        let publisher = Publisher {
            store: &self.store,
            app: &self.app,
            repo: &self.repo,
            git: &self.git,
            token: &token,
            gate: &|| Ok(()),
            holds_vault_value: &holds,
            now: &|| 1_800_000_000_000,
        };
        publisher.run(scope(index), action)
    }

    fn forget_done(&self) {
        self.store
            .lock()
            .execute("UPDATE bot_publishes SET state='intent', done_ms=NULL", [])
            .expect("reset");
    }
}

fn scope(index: Option<u32>) -> Scope<'static> {
    Scope {
        organization: "o",
        project: "p",
        item: "w1",
        state: "building",
        attempt: 1,
        step: "publish",
        index,
        run: None,
    }
}

fn proof() -> ProofV1 {
    serde_json::from_value(serde_json::json!({
        "item": "w1", "issue": 7, "spec": {"sha256": "spec"}, "base": BASE, "head": HEAD,
        "commits": [{"sha": HEAD, "role": "test"}],
        "checks": [], "zone": {"result": "pass", "protected": []}, "scope": {"files": 1, "lines": 2},
        "review": {"model": "reviewer", "verdict": "merge", "rounds": 1, "findings": {"must": 0, "should": 0}},
        "writer": {"tool": "w", "model": "model", "effort": "high", "runs": 1, "stepUp": false},
        "cost": {"units": 1.0, "tokens": 5}, "outputs": []
    })).expect("proof")
}

fn crash_both_ways(
    make: impl Fn(&Rig) -> Result<Row, Failure>,
    prepare: impl Fn(&Rig),
    acts: usize,
) {
    let before = Rig::new();
    prepare(&before);
    let base = before.write.acts().len();
    before
        .store
        .publish_intent(Intent {
            key: "w1:building:1:publish:x",
            scope: scope(None),
            action: "x",
            target: "t",
            sha: None,
            now: 1,
        })
        .expect("intent");
    let first = make(&before).expect("acted");
    assert_eq!(first.state, "done");
    assert_eq!(before.write.acts().len() - base, acts);

    let after = Rig::new();
    prepare(&after);
    let base = after.write.acts().len();
    make(&after).expect("acted");
    after.forget_done();
    make(&after).expect("acted again");
    assert_eq!(after.write.acts().len() - base, acts);
    let again = make(&after).expect("done key");
    assert_eq!(again.state, "done");
    assert_eq!(after.write.acts().len() - base, acts);
}

#[test]
fn draft_pr_acts_once_across_crashes() {
    let p = proof();
    crash_both_ways(
        |r| {
            r.run(
                None,
                Action::Draft {
                    branch: BRANCH,
                    title: "Fix it",
                    proof: &p,
                    summary: Some("done"),
                },
            )
        },
        |_| {},
        1,
    );
}

#[test]
fn issue_and_child_act_once_across_crashes() {
    crash_both_ways(
        |r| {
            r.run(
                None,
                Action::Issue {
                    title: "Proposal",
                    body: "Please look.",
                },
            )
        },
        |_| {},
        1,
    );
    crash_both_ways(
        |r| {
            r.run(
                None,
                Action::Child {
                    parent: 3,
                    title: "Child",
                    body: "Part one.",
                },
            )
        },
        |r| {
            r.write.add_issue(3, "parent", "someone");
        },
        2,
    );
}

#[test]
fn issues_recover_by_publish_key_without_a_clock_window() {
    let rig = Rig::new();
    let issue = || Action::Issue {
        title: "Proposal",
        body: "Please look.",
    };
    let parent = rig.run(None, issue()).unwrap().number.unwrap();
    let child = || Action::Child {
        parent,
        title: "Child",
        body: "Part one.",
    };
    let first = rig.run(Some(1), child()).unwrap().number.unwrap();
    let second = rig.run(Some(2), child()).unwrap().number.unwrap();
    assert_ne!(first, second);
    assert_eq!(rig.write.parent(first), Some(parent));
    assert_eq!(rig.write.parent(second), Some(parent));

    rig.forget_done();
    assert_eq!(rig.run(None, issue()).unwrap().number, Some(parent));
    assert_eq!(rig.run(Some(1), child()).unwrap().number, Some(first));
    assert_eq!(rig.run(Some(2), child()).unwrap().number, Some(second));
    assert_eq!(rig.write.issues().len(), 3);
    assert!(rig.write.calls().iter().any(|(method, path)| {
        method == "GET" && path.contains("/issues?creator=notchling-agents%5Bbot%5D")
    }));
    assert!(!rig
        .write
        .calls()
        .iter()
        .any(|(_, path)| path.contains("since=")));
}

#[test]
fn an_untracked_legacy_marker_blocks_a_duplicate_issue() {
    let rig = Rig::new();
    rig.write.add_issue(37, &marker("w1"), APP_LOGIN);
    assert_eq!(
        rig.run(
            None,
            Action::Issue {
                title: "Proposal",
                body: "Please look.",
            },
        ),
        Err(Failure::Refused("issue_duplicate"))
    );
    assert!(rig.write.acts().is_empty());
    rig.store
        .lock()
        .execute(
            "UPDATE bot_publishes SET state='done', number=37 WHERE action='issue'",
            [],
        )
        .unwrap();
    let child = rig
        .run(
            Some(1),
            Action::Child {
                parent: 37,
                title: "Child",
                body: "Part one.",
            },
        )
        .unwrap();
    assert_eq!(rig.write.parent(child.number.unwrap()), Some(37));
}

#[test]
fn label_unlabel_and_comment_act_once_across_crashes() {
    crash_both_ways(
        |r| {
            r.run(
                None,
                Action::Label {
                    issue: 5,
                    label: "notchling:ready",
                    add: true,
                },
            )
        },
        |_| {},
        1,
    );
    crash_both_ways(
        |r| {
            r.run(
                None,
                Action::Comment {
                    issue: 5,
                    body: "Status.",
                },
            )
        },
        |_| {},
        1,
    );
    crash_both_ways(
        |r| {
            r.run(
                None,
                Action::Label {
                    issue: 5,
                    label: "notchling:ready",
                    add: false,
                },
            )
        },
        |r| {
            r.run(
                Some(9),
                Action::Label {
                    issue: 5,
                    label: "notchling:ready",
                    add: true,
                },
            )
            .expect("added");
        },
        1,
    );
}

#[test]
fn ready_acts_once_across_crashes() {
    let p = proof();
    let make = |r: &Rig| {
        let draft = r.run(
            None,
            Action::Draft {
                branch: BRANCH,
                title: "Fix it",
                proof: &p,
                summary: None,
            },
        )?;
        r.run(
            Some(1),
            Action::Ready {
                pull: draft.number.unwrap_or(0),
                sha: HEAD,
            },
        )
    };
    let rig = Rig::new();
    let row = make(&rig).expect("ready");
    assert_eq!(rig.write.pulls()[0]["draft"], false);
    assert_eq!(
        rig.write
            .acts()
            .iter()
            .filter(|(_, p)| p == "/graphql")
            .count(),
        1
    );
    rig.forget_done();
    make(&rig).expect("again");
    assert_eq!(
        rig.write
            .acts()
            .iter()
            .filter(|(_, p)| p == "/graphql")
            .count(),
        1
    );
    assert_eq!(
        rig.write
            .acts()
            .iter()
            .filter(|(_, p)| p.ends_with("/pulls"))
            .count(),
        1
    );
    assert_eq!(row.action, "ready");
}

#[test]
fn a_comment_is_edited_in_place_and_a_child_is_linked() {
    let rig = Rig::new();
    rig.run(
        None,
        Action::Comment {
            issue: 5,
            body: "one",
        },
    )
    .expect("made");
    rig.run(
        Some(2),
        Action::Comment {
            issue: 5,
            body: "two",
        },
    )
    .expect("edited");
    let comments = rig.write.comments();
    assert_eq!(comments.len(), 1);
    assert!(comments[0]["body"]
        .as_str()
        .unwrap_or("")
        .starts_with("two"));
    rig.write.add_issue(3, "parent", "someone");
    let child = rig
        .run(
            None,
            Action::Child {
                parent: 3,
                title: "c",
                body: "b",
            },
        )
        .expect("child");
    assert_eq!(rig.write.parent(child.number.unwrap_or(0)), Some(3));
}

fn head() -> Head<'static> {
    Head {
        issue: 7,
        branch: BRANCH,
        base: BASE,
        sha: HEAD,
        own: &[],
    }
}

#[test]
fn a_push_with_the_push_switch_off_never_reaches_git() {
    let rig = Rig::gated(vec![Permission::Pr, Permission::Issues]);
    let refused = rig.run(None, Action::Push(head())).expect_err("push off");
    assert_eq!(refused, Failure::Refused("permission_off_push"));
    let pushed = |rig: &Rig| {
        rig.git
            .pushed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    };
    assert_eq!(pushed(&rig), 0);
    let on = Rig::gated(vec![Permission::Push]);
    on.run(None, Action::Push(head())).expect("push on");
    assert_eq!(pushed(&on), 1);
}

#[test]
fn a_push_runs_once_and_only_for_an_agent_branch() {
    let rig = Rig::new();
    let head = Head {
        issue: 7,
        branch: BRANCH,
        base: BASE,
        sha: HEAD,
        own: &[],
    };
    rig.run(None, Action::Push(Head { ..head }))
        .expect("pushed");
    rig.run(
        None,
        Action::Push(Head {
            issue: 7,
            branch: BRANCH,
            base: BASE,
            sha: HEAD,
            own: &[],
        }),
    )
    .expect("done key");
    assert_eq!(
        rig.git
            .pushed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len(),
        1
    );
    for bad in [
        "main",
        "agent/8-other",
        "agent/7-Bad",
        "agent/7-",
        "refs/heads/agent/7-x",
    ] {
        let error = rig
            .run(
                Some(3),
                Action::Push(Head {
                    issue: 7,
                    branch: bad,
                    base: BASE,
                    sha: HEAD,
                    own: &[],
                }),
            )
            .expect_err("refused");
        assert_eq!(error, Failure::Refused("bad_publish_target"), "{bad}");
    }
    assert_eq!(
        rig.git
            .pushed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len(),
        1
    );
}

#[test]
fn a_push_that_failed_runs_again_under_the_same_key() {
    let rig = Rig::new();
    let push = || {
        Action::Push(Head {
            issue: 7,
            branch: BRANCH,
            base: BASE,
            sha: HEAD,
            own: &[],
        })
    };
    rig.git
        .broken
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let failed = rig.run(None, push()).expect_err("failed");
    assert_eq!(failed, Failure::Failed("git_push"));
    let row = rig.run(None, push()).expect("pushed");
    assert_eq!(row.state, "done");
    assert_eq!(
        rig.git
            .pushed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len(),
        2
    );
}

#[test]
fn private_key_prose_is_publishable_but_pem_headers_are_refused() {
    let rig = Rig::new();
    rig.run(
        None,
        Action::Issue {
            title: "Rotate the private key",
            body: "Document PRIVATE KEY handling.",
        },
    )
    .unwrap();
    for header in [
        "-----BEGIN PRIVATE KEY-----",
        "-----BEGIN RSA PRIVATE KEY-----",
    ] {
        assert_eq!(
            rig.run(
                Some(1),
                Action::Comment {
                    issue: 5,
                    body: header
                }
            ),
            Err(Failure::Refused("secret_in_body"))
        );
    }
    assert!(rig.write.comments().is_empty());
}

#[test]
fn bodies_are_checked_and_neutralized() {
    let rig = Rig::new();
    let big = "x".repeat(60_001);
    assert_eq!(
        rig.run(
            Some(1),
            Action::Issue {
                title: "t",
                body: &big
            }
        ),
        Err(Failure::Refused("bad_body"))
    );
    assert_eq!(
        rig.run(
            Some(2),
            Action::Issue {
                title: "t",
                body: "-----BEGIN PRIVATE KEY-----\nabc"
            }
        ),
        Err(Failure::Refused("secret_in_body"))
    );
    assert_eq!(
        rig.run(
            Some(3),
            Action::Comment {
                issue: 5,
                body: &format!("token {FAKE_TOKEN}")
            }
        ),
        Err(Failure::Refused("secret_in_body"))
    );
    rig.vault
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push("hunter2hunter2".into());
    assert_eq!(
        rig.run(
            Some(4),
            Action::Comment {
                issue: 5,
                body: "my password is hunter2hunter2"
            }
        ),
        Err(Failure::Refused("secret_in_body"))
    );
    assert_eq!(
        rig.run(
            Some(5),
            Action::Issue {
                title: "t",
                body: "<!-- notchling:item=other -->"
            }
        ),
        Err(Failure::Refused("bad_body"))
    );
    assert!(rig.write.issues().is_empty() && rig.write.comments().is_empty());
    rig.run(
        Some(6),
        Action::Issue {
            title: "t",
            body: "hi @bob, this closes #5 and Fixes owner/name#6",
        },
    )
    .expect("filed");
    let body = rig.write.issues()[0]["body"]
        .as_str()
        .unwrap_or("")
        .to_string();
    assert!(!body.contains("@bob") && !body.contains("closes #5") && !body.contains("Fixes owner"));
    assert!(body.lines().any(|l| l == "<!-- notchling:item=w1 -->"));
    let p = proof();
    rig.run(
        Some(7),
        Action::Draft {
            branch: BRANCH,
            title: "Fix",
            proof: &p,
            summary: Some("fixes #9 @alice"),
        },
    )
    .expect("draft");
    let body = rig.write.pulls()[0]["body"]
        .as_str()
        .unwrap_or("")
        .to_string();
    assert!(body.ends_with("Refs #7\nAgent-Model: model\n"));
    assert!(!body.contains("@alice") && !body.contains("fixes #9"));
    assert!(body.len() <= text::BODY_MAX);
}

#[test]
fn a_moved_pull_or_a_foreign_issue_is_not_taken_over() {
    let rig = Rig::new();
    let p = proof();
    let draft = rig
        .run(
            None,
            Action::Draft {
                branch: BRANCH,
                title: "Fix",
                proof: &p,
                summary: None,
            },
        )
        .expect("draft");
    rig.write.set_pull_head(
        draft.number.unwrap_or(0),
        "cccccccccccccccccccccccccccccccccccccccc",
    );
    rig.forget_done();
    assert_eq!(
        rig.run(
            None,
            Action::Draft {
                branch: BRANCH,
                title: "Fix",
                proof: &p,
                summary: None
            }
        ),
        Err(Failure::Refused("pull_moved"))
    );
    let row = rig
        .store
        .publishes(Query {
            organization: Some("o"),
            item: None,
            project: None,
            limit: 10,
            before: None,
        })
        .expect("rows");
    assert_eq!(row[0].state, "refused");

    rig.write.add_issue(
        40,
        "<!-- notchling:publish=w1:building:1:publish:issue -->",
        "stranger",
    );
    rig.run(
        None,
        Action::Issue {
            title: "t",
            body: "b",
        },
    )
    .expect("own issue");
    assert_eq!(rig.write.issues().len(), 2);
}

#[test]
fn a_later_push_rewrites_the_proof_in_the_pull_request_text() {
    const NEXT: &str = "dddddddddddddddddddddddddddddddddddddddd";
    let rig = Rig::new();
    let draft = |index, proof: &ProofV1| {
        rig.run(
            Some(index),
            Action::Draft {
                branch: BRANCH,
                title: "Fix",
                proof,
                summary: None,
            },
        )
    };
    let made = draft(1, &proof()).expect("draft");
    let mut second = proof();
    second.head = NEXT.into();
    let told = draft(2, &second).expect("told");
    assert_eq!(told.number, made.number);
    let pull = rig.write.pulls().remove(0);
    let body = pull["body"].as_str().unwrap_or_default();
    assert!(body.contains(&format!("\"head\": \"{NEXT}\"")), "{body}");

    rig.write.set_pull_head(made.number.unwrap_or(0), NEXT);
    let acts = rig.write.acts().len();
    draft(3, &second).expect("nothing new to say");
    assert_eq!(rig.write.acts().len(), acts);
}

#[test]
fn a_reused_key_for_another_target_is_refused() {
    let rig = Rig::new();
    rig.run(
        None,
        Action::Comment {
            issue: 5,
            body: "x",
        },
    )
    .expect("made");
    assert_eq!(
        rig.run(
            None,
            Action::Comment {
                issue: 6,
                body: "x"
            }
        ),
        Err(Failure::Refused("publish_key_reused"))
    );
}

#[test]
fn the_token_is_cached_and_dropped_on_a_401() {
    let rig = Rig::new();
    rig.run(
        Some(1),
        Action::Label {
            issue: 5,
            label: "notchling:ready",
            add: true,
        },
    )
    .expect("one");
    rig.run(
        Some(2),
        Action::Label {
            issue: 5,
            label: "notchling:stuck",
            add: true,
        },
    )
    .expect("two");
    assert_eq!(rig.write.mints(), 1);
    rig.write.reject_token();
    assert_eq!(
        rig.run(
            Some(3),
            Action::Label {
                issue: 5,
                label: "notchling:review",
                add: true
            }
        ),
        Err(Failure::Failed("github_auth"))
    );
    assert_eq!(
        rig.run(
            Some(4),
            Action::Label {
                issue: 5,
                label: "notchling:review",
                add: true
            }
        ),
        Err(Failure::Failed("github_auth"))
    );
    assert_eq!(rig.write.mints(), 2);
}

#[test]
fn nothing_the_publisher_records_holds_the_token_or_the_jwt() {
    let rig = Rig::new();
    let p = proof();
    rig.run(
        None,
        Action::Draft {
            branch: BRANCH,
            title: "Fix",
            proof: &p,
            summary: None,
        },
    )
    .expect("draft");
    rig.run(
        Some(1),
        Action::Issue {
            title: "t",
            body: "b",
        },
    )
    .expect("issue");
    rig.run(
        Some(2),
        Action::Comment {
            issue: 5,
            body: "status",
        },
    )
    .expect("comment");
    let rows = rig
        .store
        .publishes(Query {
            organization: Some("o"),
            item: None,
            project: None,
            limit: 50,
            before: None,
        })
        .expect("rows");
    let text = format!("{rows:?}");
    for secret in [FAKE_TOKEN, FAKE_JWT] {
        assert!(!text.contains(secret) && !rig.write.seen_anywhere(secret));
    }
}

#[test]
fn the_ledger_pages_and_finds_filed_issues() {
    let rig = Rig::new();
    let row = rig
        .run(
            None,
            Action::Issue {
                title: "t",
                body: "b",
            },
        )
        .expect("issue");
    let number = row.number.unwrap_or(0);
    assert_eq!(
        rig.store
            .filed_issue("o", "p", &rig.repo, number, Some("w1"))
            .expect("lookup"),
        Some("w1".into())
    );
    assert_eq!(
        rig.store
            .filed_issue("o", "p", &rig.repo, number, Some("other"))
            .expect("lookup"),
        None
    );
    assert_eq!(
        rig.store
            .filed_issue("o", "p", &rig.repo, number + 1, None)
            .expect("lookup"),
        None
    );
    let rows = rig
        .store
        .publishes(Query {
            organization: Some("o"),
            item: Some("w1"),
            project: None,
            limit: 1,
            before: None,
        })
        .expect("rows");
    assert_eq!(rows.len(), 1);
    let none = rig
        .store
        .publishes(Query {
            organization: Some("x"),
            item: None,
            project: None,
            limit: 10,
            before: None,
        })
        .expect("rows");
    assert!(none.is_empty());
}

#[test]
fn every_issue_gets_a_branch_that_can_be_published() {
    for (title, branch) in [
        ("Fix the count", "agent/7-fix-the-count"),
        (
            "The notch shows an old count when a Mac wakes",
            "agent/7-the-notch-shows-an-old-count-when-a-mac",
        ),
        ("  [notch] -- Two   dashes!", "agent/7-notch-two-dashes"),
        ("\u{6570}\u{304c}\u{53e4}\u{3044}", "agent/7-issue"),
        ("", "agent/7-issue"),
    ] {
        let named = text::branch_name(7, title);
        assert_eq!(named, branch, "{title}");
        assert!(text::valid_branch(&named, 7), "{title}");
        assert!(crate::bots::commit_split::branch_ok(&named), "{title}");
    }
}

#[test]
fn a_title_or_branch_no_pull_request_can_have_is_named() {
    let bad_title = Err(Failure::Refused("bad_title"));
    let good = "agent/7-fix";
    assert_eq!(text::check_names(good, 7, "Fix it"), Ok(()));
    assert_eq!(text::check_names(good, 7, "Fix\u{200b} it"), bad_title);
    assert_eq!(text::check_names(good, 7, " "), bad_title);
    for branch in ["agent/7-fix-", "agent/7-", "agent/8-fix"] {
        assert_eq!(
            text::check_names(branch, 7, "Fix it"),
            Err(Failure::Refused("bad_branch"))
        );
    }
}
