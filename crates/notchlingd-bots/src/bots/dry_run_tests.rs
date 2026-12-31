use crate::bots_cli::{own, plan, Plan, FLAGS, USAGE};
use crate::bots_publish_ops::PublishOps;
use crate::bots_review::ops::ReviewOps;
use crate::bots_verify::tests::{rig, Rig, PROJECT};
use crate::bots_verify_ops::VerifyOps;
use crate::consent_testkit::{agent_caller, app_caller};
use crate::jobs_cli::scan_with_flags;
use crate::op_group::OpGroup;
use crate::setup_testkit::{cards, snapshot, Cards, Snapshot};
use notchling_local_api::ops;
use notchling_work::bots::personal::home::homes_root;
use notchling_work::bots::personal::threads::Threads;
use notchling_work::bots::personal::BotHome;
use notchling_work::bots::verify_settings::Post;
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
enum Group {
    Bots,
    Publish,
    Review,
    Verify,
    Replay,
    Personal,
}

struct World {
    r: Rig,
    review: Arc<ReviewOps>,
    verify: Arc<VerifyOps>,
    publish: Arc<PublishOps>,
    replay: crate::bots_replay::tests::Setup,
    personal: Arc<crate::bots_personal_ops::PersonalOps>,
    personal_cards: Cards,
    root: std::path::PathBuf,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn planned(words: &[&str]) -> Result<Plan, String> {
    let raw: Vec<String> = words.iter().map(|w| w.to_string()).collect();
    plan(&scan_with_flags(&raw, USAGE, &own(), FLAGS)?)
}

fn remembers(personal: &crate::bots_personal_ops::PersonalOps, root: &std::path::Path) {
    let call = |op: &str, body: Value| personal.call(&app_caller(), op, &body).unwrap();
    let fact = json!({"bot": "assistant", "text": "The owner plays the piano"});
    let staged = call(ops::BOTS_MEMORY_PROPOSE, fact);
    let approve = json!({"bot": "assistant", "approve": staged["staged"]});
    call(ops::BOTS_MEMORY_APPLY, approve);
    let home = BotHome::new(root, "personal", "assistant").unwrap();
    let notes = Threads::new(&home);
    notes.set("ferry", "Ask about the ferry").unwrap();
    let homes = snapshot(&homes_root(root));
    for text in ["plays the piano", "about the ferry"] {
        let holds = |held: &[u8]| String::from_utf8_lossy(held).contains(text);
        assert!(homes.iter().any(|(_, _, held)| holds(held)), "{text}");
    }
}

fn world() -> World {
    let r = rig("dry-run");
    let folder = r.root.to_string_lossy().into_owned();
    r.ops.c.who.lock().unwrap().folder = Some(folder);
    let fleet = crate::bots_checks::tests::FakeFleet::new(&[("w1", true)]);
    let dir = r.root.join("checks");
    let checks = crate::bots_checks::NodeChecks::new(
        r.ops.store.clone(),
        fleet,
        Arc::new(notchling_work::bots::outputs::OutputStore::new(&dir)),
        Arc::new(crate::bots_checks::tests::FakeBundler),
        dir.join("bundles"),
        Arc::new(|| 1_000),
    );
    r.ops.ops.bind_checks(Arc::new(checks));
    r.verifier
        .set_app_state(Arc::new(|_| crate::bots_verify::AppView {
            id: Some("1".into()),
            grants: String::new(),
        }));
    let probe =
        crate::bots_publish_probe::tests::rig(Ok(crate::bots_publish_probe::tests::target()));
    let publish = PublishOps::new(r.ops.store.clone(), r.ops.ops.clone(), probe.probe);
    let root = std::env::temp_dir().join(format!("nl-dry-run-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let personal = crate::bots_personal_ops::tests::installed(
        &root,
        crate::bots_personal_ops::tests::held().0,
    );
    personal.bind_who(Arc::new(|_| Some("personal".into())));
    remembers(&personal, &root);
    let personal_cards = cards("dry-run-personal");
    personal.bind_consent(personal_cards.consent.clone());
    World {
        review: ReviewOps::new(r.ops.ops.clone()),
        verify: VerifyOps::new(r.verifier.clone(), r.ops.ops.clone()),
        publish,
        replay: crate::bots_replay::tests::one_case("dry-run-replay"),
        personal,
        personal_cards,
        root,
        r,
    }
}

impl World {
    fn group(&self, group: Group) -> &dyn OpGroup {
        match group {
            Group::Bots => &*self.r.ops.ops,
            Group::Publish => &*self.publish,
            Group::Review => &*self.review,
            Group::Verify => &*self.verify,
            Group::Replay => &*self.replay.replay,
            Group::Personal => &*self.personal,
        }
    }

    fn state(&self) -> String {
        let store = &self.r.ops.store;
        let instances = store.list_instances(None, None).unwrap();
        let triggers: Vec<_> = instances
            .iter()
            .map(|i| store.list_triggers(&i.bot, &i.project).unwrap())
            .collect();
        let grants: Vec<_> = instances
            .iter()
            .map(|i| store.live_grants(&i.bot, &i.project, 0).unwrap())
            .collect();
        format!(
            "{instances:?}{triggers:?}{grants:?}{:?}{:?}{:?}{:?}{:?}",
            store.review_settings(PROJECT).unwrap(),
            store.verify_settings(PROJECT).unwrap(),
            store.work_status_on(PROJECT).unwrap(),
            store.marks("personal").unwrap(),
            store.plan_shortcut(PROJECT).unwrap(),
        )
    }

    fn remembered(&self) -> Snapshot {
        snapshot(&homes_root(&self.root))
    }

    fn cards(&self) -> usize {
        let open = |consent: &crate::consent_ops::ConsentOps| {
            consent.store().open_rows().unwrap_or_default().len()
        };
        open(&self.r.ops.ops.consent)
            + open(&self.replay.r.ops.consent)
            + open(&self.personal_cards.consent)
    }

    fn trigger(&self, bot: &str) -> (String, String) {
        let found = self.r.ops.store.list_triggers(bot, PROJECT).unwrap();
        let first = found.first().expect("a trigger");
        (first.id.clone(), first.recipe.clone())
    }

    fn creates_nothing(&self, group: Group, words: &[&str]) {
        let args: Vec<&str> = words
            .iter()
            .copied()
            .chain(["--dry-run", "--json"])
            .collect();
        let (op, body) = match planned(&args) {
            Ok(Plan::Call(op, body) | Plan::Card(op, body)) => (op, body),
            Err(why) => panic!("{words:?}: {why}"),
        };
        let (state, cards) = (self.state(), self.cards());
        let remembered = self.remembered();
        let reply: Value = self
            .group(group)
            .call(&agent_caller(), op, &body)
            .unwrap_or_else(|e| panic!("{words:?}: {e:?}"));
        assert_eq!(reply["dryRun"], json!(true), "{words:?}: {reply}");
        assert_eq!(self.cards(), cards, "{words:?} made a card");
        assert_eq!(self.state(), state, "{words:?} changed something");
        assert!(self.remembered() == remembered, "{words:?} changed memory");
    }
}

#[test]
fn every_bot_command_that_offers_a_dry_run_creates_nothing() {
    let w = world();
    let (trigger, recipe) = w.trigger("reviewer");
    let p = PROJECT;
    let widening: &[(Group, &[&str])] = &[
        (Group::Bots, &["propose", "maintainer", "--project", "p2"]),
        (Group::Bots, &["install", "maintainer", "--project", "p2"]),
        (
            Group::Bots,
            &[
                "trigger",
                "add",
                "reviewer",
                "--project",
                p,
                "--recipe",
                &recipe,
                "manual",
            ],
        ),
        (Group::Bots, &["trigger", "remove", &trigger]),
        (Group::Bots, &["trigger", "off", &trigger]),
        (Group::Bots, &["level", "watch", "--project", p]),
        (Group::Bots, &["level", "active", "--project", p]),
        (
            Group::Publish,
            &["probe", "publish", "--issue", "7", "--project", p],
        ),
        (Group::Bots, &["mark", "w1", "checks", "on"]),
        (
            Group::Bots,
            &["grant", "builder", "--project", p, "--publish", "push"],
        ),
        (Group::Bots, &["renew", "reviewer", "--project", p]),
        (Group::Bots, &["shortcut", "--project", p, "on"]),
        (Group::Replay, &["replay", "notchling"]),
        (Group::Verify, &["work-status", "--project", p, "on"]),
        (
            Group::Review,
            &["review", "settings", "--project", p, "--post", "on"],
        ),
        (
            Group::Verify,
            &["verify", "settings", "--project", p, "--post", "auto"],
        ),
        (Group::Personal, &["memory", "forget", "assistant", "--all"]),
    ];
    for (group, words) in widening {
        w.creates_nothing(*group, words);
    }

    let store = &w.r.ops.store;
    let mut review = store.review_settings(p).unwrap();
    review.post = true;
    store.put_review_settings(p, &review).unwrap();
    let mut verify = store.verify_settings(p).unwrap();
    verify.post = Post::Auto;
    store.put_verify_settings(p, &verify).unwrap();
    store.put_work_status(p, true).unwrap();
    let narrowing: &[(Group, &[&str])] = &[
        (
            Group::Review,
            &["review", "settings", "--project", p, "--post", "off"],
        ),
        (
            Group::Verify,
            &["verify", "settings", "--project", p, "--post", "off"],
        ),
        (Group::Verify, &["work-status", "--project", p, "off"]),
    ];
    for (group, words) in narrowing {
        w.creates_nothing(*group, words);
    }
}

#[test]
fn a_bot_command_with_no_dry_run_is_refused_instead_of_acting() {
    for words in [
        &["verdict", "send", "7"][..],
        &["pr", "ready", "5"],
        &["stop", "--project", "p"],
        &["remove", "assistant"],
        &[
            "secret",
            "request",
            "assistant",
            "key",
            "--connector",
            "notion",
        ],
        &["issue", "open", "--title", "t", "--body-file", "Cargo.toml"],
        &["review", "5", "--project", "p"],
    ] {
        assert!(planned(words).is_ok(), "{words:?}");
        let dry: Vec<&str> = words.iter().copied().chain(["--dry-run"]).collect();
        let why = planned(&dry).err().expect("refused");
        assert!(why.starts_with("This command has no --dry-run."), "{why}");
    }
}
