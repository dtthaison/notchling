use std::cell::RefCell;
use std::path::{Path, PathBuf};

use super::generate::{
    generate, CardReason, GenCaps, GenContext, GenError, GenKind, GenLedger, GenRequest, Generator,
    Muse, MuseClient, Outcome,
};
use super::sniff_tests::png;
use super::store::{MediaStore, Put};
use super::tempfile;
use super::{Origin, Trust};

#[derive(Default)]
struct FakeMuse {
    calls: RefCell<Vec<(String, usize)>>,
    write_link: bool,
    write_script: bool,
}

impl MuseClient for FakeMuse {
    fn image(&self, prompt: &str, refs: &[PathBuf], out: &Path) -> Result<Vec<PathBuf>, String> {
        self.calls
            .borrow_mut()
            .push((prompt.to_string(), refs.len()));
        for r in refs {
            assert!(r.exists());
        }
        if self.write_script {
            let p = out.join("x.png");
            std::fs::write(&p, b"#!/bin/sh\n").unwrap();
            return Ok(vec![p]);
        }
        if self.write_link {
            let p = out.join("link.png");
            #[cfg(unix)]
            std::os::unix::fs::symlink("/etc/hosts", &p).unwrap();
            return Ok(vec![p]);
        }
        let p = out.join("made.png");
        std::fs::write(&p, png(12, 12)).unwrap();
        Ok(vec![p])
    }

    fn video(&self, _: &str, _: &[PathBuf], _: u32, _: &Path) -> Result<Vec<PathBuf>, String> {
        Err("no video in the fake".into())
    }

    fn speech(&self, _: &str, _: &Path) -> Result<Vec<PathBuf>, String> {
        Err("no speech in the fake".into())
    }
}

struct Env {
    dir: tempfile::TempDir,
    store: MediaStore,
    ledger: GenLedger,
}

fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let store = MediaStore::open(
        dir.path().join("home/media"),
        dir.path().join("rows/bot.json"),
        u64::MAX,
    );
    let ledger = GenLedger::open(dir.path().join("rows/bot.generations.json"));
    Env { dir, store, ledger }
}

fn ctx<'a>(scratch: &'a Path, granted: &'a [String], approved: bool) -> GenContext<'a> {
    GenContext {
        day: "2026-12-11",
        now: 1_000,
        tainted: false,
        private_run: false,
        refs_granted: granted,
        approved,
        run: Some("run-1".into()),
        trigger: Some("chat".into()),
        prompt_output: Some("o-7".into()),
        scratch,
    }
}

fn image_req(prompt: &str, refs: Vec<String>) -> GenRequest {
    GenRequest {
        kind: GenKind::Image,
        prompt: prompt.into(),
        references: refs,
        seconds: None,
    }
}

#[test]
fn muse_makes_an_item_with_provenance_and_the_ai_label() {
    let mut e = env();
    let muse = Muse {
        client: FakeMuse::default(),
        model: Some("muse-image".into()),
    };
    let gens: [&dyn Generator; 1] = [&muse];
    let scratch = e.dir.path().join("scratch");
    let out = generate(
        &mut e.store,
        &mut e.ledger,
        &gens,
        &GenCaps::default(),
        &image_req("a red square", vec![]),
        &ctx(&scratch, &[], false),
    )
    .unwrap();
    let Outcome::Made { generator, items } = out else {
        panic!("expected made");
    };
    assert_eq!(generator, "muse");
    let item = &items[0];
    assert!(item.ai_generated);
    assert_eq!(item.origin, Origin::Made);
    assert_eq!(item.provenance.generator.as_deref(), Some("muse"));
    assert_eq!(item.provenance.model.as_deref(), Some("muse-image"));
    assert_eq!(item.provenance.run.as_deref(), Some("run-1"));
    assert_eq!(item.provenance.prompt_output.as_deref(), Some("o-7"));
    assert!(item.provenance.prompt_sha256.is_some());
    assert_eq!(e.ledger.used("2026-12-11", GenKind::Image), 1);
    assert_eq!(std::fs::read_dir(&scratch).unwrap().count(), 0);
}

#[test]
fn a_generation_past_a_cap_raises_a_card() {
    let mut e = env();
    let muse = Muse {
        client: FakeMuse::default(),
        model: None,
    };
    let gens: [&dyn Generator; 1] = [&muse];
    let caps = GenCaps {
        images: 1,
        ..GenCaps::default()
    };
    let scratch = e.dir.path().join("scratch");
    let first = generate(
        &mut e.store,
        &mut e.ledger,
        &gens,
        &caps,
        &image_req("one", vec![]),
        &ctx(&scratch, &[], false),
    )
    .unwrap();
    assert!(matches!(first, Outcome::Made { .. }));
    let second = generate(
        &mut e.store,
        &mut e.ledger,
        &gens,
        &caps,
        &image_req("two", vec![]),
        &ctx(&scratch, &[], false),
    )
    .unwrap();
    assert_eq!(
        second,
        Outcome::Card {
            generator: "muse".into(),
            reasons: vec![CardReason::OverCap {
                kind: GenKind::Image,
                used: 1,
                cap: 1,
                asked: 1
            }]
        }
    );
    assert_eq!(muse.client.calls.borrow().len(), 1);
    let approved = generate(
        &mut e.store,
        &mut e.ledger,
        &gens,
        &caps,
        &image_req("two", vec![]),
        &ctx(&scratch, &[], true),
    )
    .unwrap();
    assert!(matches!(approved, Outcome::Made { .. }));
}

#[test]
fn a_private_picture_goes_to_a_generator_only_after_a_card() {
    let mut e = env();
    let photo = png(9, 9);
    let mut put = Put::new(&photo, Origin::Owner, Trust::Owner, 1);
    put.private = true;
    let id = e.store.put(put).unwrap().item.id;
    let muse = Muse {
        client: FakeMuse::default(),
        model: None,
    };
    let gens: [&dyn Generator; 1] = [&muse];
    let scratch = e.dir.path().join("scratch");
    let none: Vec<String> = vec![];
    let refused = generate(
        &mut e.store,
        &mut e.ledger,
        &gens,
        &GenCaps::default(),
        &image_req("edit it", vec![id.clone()]),
        &ctx(&scratch, &none, false),
    )
    .unwrap_err();
    assert_eq!(refused, GenError::RefsNotGranted);
    let granted = vec!["muse".to_string()];
    let card = generate(
        &mut e.store,
        &mut e.ledger,
        &gens,
        &GenCaps::default(),
        &image_req("edit it", vec![id.clone()]),
        &ctx(&scratch, &granted, false),
    )
    .unwrap();
    assert_eq!(
        card,
        Outcome::Card {
            generator: "muse".into(),
            reasons: vec![CardReason::PrivateReference(id.clone())]
        }
    );
    assert!(muse.client.calls.borrow().is_empty());
    let made = generate(
        &mut e.store,
        &mut e.ledger,
        &gens,
        &GenCaps::default(),
        &image_req("edit it", vec![id.clone()]),
        &ctx(&scratch, &granted, true),
    )
    .unwrap();
    let Outcome::Made { items, .. } = made else {
        panic!("expected made");
    };
    assert_eq!(muse.client.calls.borrow()[0].1, 1);
    assert_eq!(items[0].provenance.parents, vec![id]);
    assert!(items[0].ai_generated);
    assert!(items[0].private);
}

#[test]
fn a_ledger_that_cannot_be_read_counts_as_full_and_records_nothing() {
    let mut e = env();
    let path = e.dir.path().join("rows/bot.generations.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"{not json").unwrap();
    e.ledger = GenLedger::open(path.clone());
    assert!(e.ledger.broken());
    assert_eq!(e.ledger.used("2026-12-11", GenKind::Image), u32::MAX);
    let muse = Muse {
        client: FakeMuse::default(),
        model: None,
    };
    let gens: [&dyn Generator; 1] = [&muse];
    let scratch = e.dir.path().join("scratch");
    let card = generate(
        &mut e.store,
        &mut e.ledger,
        &gens,
        &GenCaps::default(),
        &image_req("a cat", vec![]),
        &ctx(&scratch, &[], false),
    )
    .unwrap();
    assert!(matches!(card, Outcome::Card { .. }));
    assert!(generate(
        &mut e.store,
        &mut e.ledger,
        &gens,
        &GenCaps::default(),
        &image_req("a cat", vec![]),
        &ctx(&scratch, &[], true),
    )
    .is_err());
    assert!(muse.client.calls.borrow().is_empty());
    assert_eq!(std::fs::read(&path).unwrap(), b"{not json");
}

#[test]
fn a_failed_generation_still_counts_against_the_cap() {
    let mut e = env();
    let muse = Muse {
        client: FakeMuse {
            write_script: true,
            ..FakeMuse::default()
        },
        model: None,
    };
    let gens: [&dyn Generator; 1] = [&muse];
    let scratch = e.dir.path().join("scratch");
    assert!(generate(
        &mut e.store,
        &mut e.ledger,
        &gens,
        &GenCaps::default(),
        &image_req("a cat", vec![]),
        &ctx(&scratch, &[], false),
    )
    .is_err());
    assert_eq!(e.ledger.used("2026-12-11", GenKind::Image), 1);
    let again = GenLedger::open(e.dir.path().join("rows/bot.generations.json"));
    assert_eq!(again.used("2026-12-11", GenKind::Image), 1);
}

#[test]
fn a_tainted_private_run_needs_a_card() {
    let mut e = env();
    let muse = Muse {
        client: FakeMuse::default(),
        model: None,
    };
    let gens: [&dyn Generator; 1] = [&muse];
    let scratch = e.dir.path().join("scratch");
    let mut c = ctx(&scratch, &[], false);
    c.tainted = true;
    c.private_run = true;
    let out = generate(
        &mut e.store,
        &mut e.ledger,
        &gens,
        &GenCaps::default(),
        &image_req("x", vec![]),
        &c,
    )
    .unwrap();
    assert!(
        matches!(out, Outcome::Card { ref reasons, .. } if reasons == &[CardReason::TaintedPrivate])
    );
}

#[test]
fn what_a_generator_writes_is_checked_like_any_file() {
    let mut e = env();
    let muse = Muse {
        client: FakeMuse {
            write_script: true,
            ..FakeMuse::default()
        },
        model: None,
    };
    let gens: [&dyn Generator; 1] = [&muse];
    let scratch = e.dir.path().join("scratch");
    let err = generate(
        &mut e.store,
        &mut e.ledger,
        &gens,
        &GenCaps::default(),
        &image_req("x", vec![]),
        &ctx(&scratch, &[], false),
    )
    .unwrap_err();
    assert_eq!(err.code(), "media_refused");
    assert!(e.store.items().is_empty());
    assert_eq!(e.ledger.used("2026-12-11", GenKind::Image), 1);
}

#[cfg(unix)]
#[test]
fn a_link_from_a_generator_is_not_followed() {
    let mut e = env();
    let muse = Muse {
        client: FakeMuse {
            write_link: true,
            ..FakeMuse::default()
        },
        model: None,
    };
    let gens: [&dyn Generator; 1] = [&muse];
    let scratch = e.dir.path().join("scratch");
    let err = generate(
        &mut e.store,
        &mut e.ledger,
        &gens,
        &GenCaps::default(),
        &image_req("x", vec![]),
        &ctx(&scratch, &[], false),
    )
    .unwrap_err();
    assert_eq!(err.code(), "media_not_regular");
}

#[test]
fn no_generator_with_room_is_an_error() {
    struct Full;
    impl Generator for Full {
        fn name(&self) -> &str {
            "full"
        }
        fn makes(&self, _: GenKind) -> bool {
            true
        }
        fn has_room(&self) -> bool {
            false
        }
        fn generate(
            &self,
            _: &super::generate::GenJob,
            _: &Path,
        ) -> Result<Vec<PathBuf>, GenError> {
            unreachable!()
        }
    }
    let mut e = env();
    let gens: [&dyn Generator; 1] = [&Full];
    let scratch = e.dir.path().join("scratch");
    let err = generate(
        &mut e.store,
        &mut e.ledger,
        &gens,
        &GenCaps::default(),
        &image_req("x", vec![]),
        &ctx(&scratch, &[], false),
    )
    .unwrap_err();
    assert_eq!(err, GenError::NoGenerator);
}
