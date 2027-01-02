use super::*;
use crate::bots_build_ports::{BuildItem, Publish, PublishAction, PublishRequest};
use crate::bots_publish::{Keys, RealPublish};
use crate::switches::SwitchFlag;
use notchling_work::bots::{BotStore, Detail, State};
use std::cell::Cell;

const SAVED: &str = "correct-horse-battery";

enum Vault {
    Holds(&'static str),
    Unread,
}

impl Keys for Vault {
    fn check_upload(&self, parts: &[&[u8]]) -> Result<(), Failure> {
        let Vault::Holds(value) = self else {
            return Err(Failure::Refused("vault_unavailable"));
        };
        let has = |part: &&[u8]| String::from_utf8_lossy(part).contains(value);
        if parts.iter().any(has) {
            return Err(Failure::Refused("secret_in_change"));
        }
        Ok(())
    }

    fn entry_in(&self, parts: &[&[u8]]) -> Option<String> {
        self.check_upload(parts)
            .is_err()
            .then(|| "mail-login".to_string())
    }

    fn jwt(&self, _: &str, _: &str, _: &str, _: &str) -> Result<Zeroizing<String>, Failure> {
        Ok(Zeroizing::new(FAKE_JWT.to_string()))
    }
}

struct Desk {
    w: World,
    write: Arc<FakeWrite>,
    publish: RealPublish,
}

fn desk(w: World, vault: Vault) -> Desk {
    git(
        &w.dir.path().join("src"),
        &[
            "push",
            "-q",
            "../remote.git",
            &format!("{}:refs/heads/main", w.base),
        ],
    );
    let write = Arc::new(FakeWrite::new("owner/name"));
    let publish = RealPublish::new(
        Arc::new(BotStore::in_memory_for_tests()),
        AppClient::new(write.clone()),
        Arc::new(vault),
        [
            SwitchFlag::in_memory("bots", "", true),
            SwitchFlag::in_memory("vault", "", true),
        ],
        w.dir.path().to_path_buf(),
        Arc::new(|| 1_800_000_000_000),
    )
    .with_remote(w.remote());
    Desk { w, write, publish }
}

fn request(action: PublishAction) -> PublishRequest {
    PublishRequest {
        item: BuildItem {
            organization: "o".into(),
            project: "p".into(),
            item: "w1".into(),
            run: None,
        },
        repo: "owner/name".into(),
        state: State::Review,
        attempt: 1,
        step: Detail::Publishing,
        ordinal: None,
        action,
    }
}

impl Desk {
    fn push(&self) -> PublishRequest {
        request(PublishAction::Push {
            branch: BRANCH.into(),
            clone: self.w.clone_path(),
            sha: self.w.head.clone(),
        })
    }

    fn reached(&self) -> bool {
        self.w.remote_refs().contains(BRANCH)
    }
}

fn with_commits(before: &str, commits: &[(&str, &str)]) -> World {
    let mut w = world("b.txt");
    let root = w.dir.path().to_path_buf();
    let src = root.join("src");
    git(&src, &["reset", "-q", "--hard", &w.base]);
    fs::write(src.join("a.txt"), before).unwrap();
    git(&src, &["commit", "-q", "-a", "-m", "before"]);
    w.base = git(&src, &["rev-parse", "HEAD"]);
    for (text, message) in commits {
        fs::write(src.join("a.txt"), text).unwrap();
        git(&src, &["commit", "-q", "-a", "-m", message]);
    }
    w.head = git(&src, &["rev-parse", "HEAD"]);
    fs::remove_dir_all(root.join("clone.git")).unwrap();
    git(&root, &["clone", "-q", "--bare", "src", "clone.git"]);
    w
}

#[test]
fn a_saved_secret_in_any_commit_of_the_change_keeps_it_on_this_mac() {
    let line = format!("token = {SAVED}\n");
    let said = format!("Fix it\n\n- with {SAVED}");
    let cases: [(&str, Vec<(&str, &str)>); 3] = [
        ("in the change", vec![("two\n", "one"), (&line, "two")]),
        (
            "added, then removed",
            vec![(&line, "one"), ("two\n", "two")],
        ),
        ("in a message", vec![("two\n", &said)]),
    ];
    for (name, commits) in cases {
        let d = desk(with_commits("one\n", &commits), Vault::Holds(SAVED));
        let refused = d.publish.publish(d.push()).unwrap_err();
        assert_eq!(refused.reason, "secret_in_change", "{name}");
        assert!(!d.reached(), "{name}");
        assert_eq!(d.publish.secret_found("w2"), None, "{name}");
        let found = d.publish.secret_found("w1");
        assert_eq!(found.as_deref(), Some("mail-login"), "{name}");
    }
}

#[test]
fn a_change_that_adds_no_saved_secret_is_pushed() {
    let old = format!("keep = {SAVED}\none\n");
    let two = format!("keep = {SAVED}\ntwo\n");
    for (name, commits) in [
        ("beside an old line", vec![(two.as_str(), "one")]),
        ("taken out", vec![("two\n", "one")]),
    ] {
        let d = desk(with_commits(&old, &commits), Vault::Holds(SAVED));
        d.publish.publish(d.push()).unwrap();
        assert!(d.reached(), "{name}");
    }
}

#[test]
fn a_vault_that_cannot_be_read_lets_nothing_out() {
    let d = desk(world("b.txt"), Vault::Unread);
    let refused = d.publish.publish(d.push()).unwrap_err();
    assert_eq!(refused.reason, "vault_unavailable");
    assert!(!d.reached());
    let issue = request(PublishAction::Issue {
        title: "t".into(),
        body: "b".into(),
    });
    let refused = d.publish.publish(issue).unwrap_err();
    assert_eq!(refused.reason, "vault_unavailable");
    assert!(d.write.issues().is_empty());
}

#[test]
fn a_saved_secret_in_a_title_or_a_text_is_never_sent() {
    let said = format!("It is {SAVED}.");
    let d = desk(world("b.txt"), Vault::Holds(SAVED));
    d.publish.publish(d.push()).unwrap();
    let acts = d.write.acts().len();
    let mut proof = crate::bots_build::empty_proof("w1", 7, &"c".repeat(64));
    proof.base = d.w.base.clone();
    proof.head = d.w.head.clone();
    for (item, action) in [
        PublishAction::Issue {
            title: said.clone(),
            body: "b".into(),
        },
        PublishAction::Issue {
            title: "t".into(),
            body: said.clone(),
        },
        PublishAction::Comment {
            number: 7,
            body: said.clone(),
        },
        PublishAction::DraftPr {
            branch: BRANCH.into(),
            title: said.clone(),
            proof: Box::new(proof),
        },
    ]
    .into_iter()
    .zip(1..)
    .map(|(action, n)| match action {
        PublishAction::DraftPr { .. } => ("w1".to_string(), action),
        _ => (format!("text-{n}"), action),
    }) {
        let mut one = request(action.clone());
        one.item.item = item.clone();
        let refused = d.publish.publish(one).unwrap_err();
        assert_eq!(refused.reason, "secret_in_change", "{action:?}");
        assert!(d.publish.secret_found(&item).is_some(), "{action:?}");
    }
    assert!(d.write.issues().is_empty());
    assert!(d.write.pulls().is_empty());
    assert_eq!(d.write.acts().len(), acts);
}

fn holds_for(
    asks: u32,
) -> (
    impl Fn() -> Result<(), &'static str>,
    std::rc::Rc<Cell<u32>>,
) {
    let seen = std::rc::Rc::new(Cell::new(0));
    let count = seen.clone();
    let still = move || {
        count.set(count.get() + 1);
        if count.get() > asks {
            Err("bot_level")
        } else {
            Ok(())
        }
    };
    (still, seen)
}

#[test]
fn a_push_asks_again_before_each_step_and_the_last_time_right_before_it_leaves() {
    let d = desk(world("b.txt"), Vault::Holds(SAVED));
    let (always, seen) = holds_for(u32::MAX);
    d.publish.publish_while(d.push(), &always).unwrap();
    assert!(d.reached());
    let asks = seen.get();
    assert!(asks >= 3, "{asks}");

    for after in 0..asks {
        let d = desk(world("b.txt"), Vault::Holds(SAVED));
        let (still, _) = holds_for(after);
        let refused = d.publish.publish_while(d.push(), &still).unwrap_err();
        assert_eq!(refused.reason, "bot_level", "{after}");
        assert!(!d.reached(), "{after}");
    }
}

#[test]
fn every_call_that_writes_on_github_asks_again_first() {
    let open = || {
        request(PublishAction::Issue {
            title: "t".into(),
            body: "b".into(),
        })
    };
    let d = desk(world("b.txt"), Vault::Holds(SAVED));
    let (always, seen) = holds_for(u32::MAX);
    d.publish.publish_while(open(), &always).unwrap();
    assert_eq!(d.write.issues().len(), 1);
    let asks = seen.get();
    assert!(asks >= 2, "{asks}");
    for after in 0..asks {
        let d = desk(world("b.txt"), Vault::Holds(SAVED));
        let (still, asked) = holds_for(after);
        let ended = d.publish.publish_while(open(), &still);
        assert_eq!(asked.get(), after + 1, "{after}");
        let refused = ended.unwrap_err();
        assert_eq!(refused.reason, "bot_level", "{after}");
        let calls = d.write.calls();
        assert!(calls.len() <= after as usize, "{after} {calls:?}");
    }
}
