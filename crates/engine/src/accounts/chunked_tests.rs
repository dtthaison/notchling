use super::*;
use crate::accounts::fake::MemoryKeychain;
use crate::accounts::generic_password::FakeKeychain;
use crate::accounts::keychain::Keys;
use std::sync::Arc;

const CODEX: &str = "Notchling Codex";

fn fake_value(len: usize) -> String {
    let pattern = "FAKE-not-a-token-0123456789abcdefABCDEF+/";
    pattern.chars().cycle().take(len).collect()
}

#[test]
fn a_long_value_is_split_and_read_back_whole() {
    for len in [4_000, 5_500, 8_192] {
        let kc = FakeKeychain::new();
        let value = fake_value(len);
        write(&Plain(&kc), CODEX, "u:w", &value).unwrap();
        let header = kc.get(CODEX, "u:w").unwrap();
        assert!(header.starts_with(HEADER), "{header}");
        let n = len.div_ceil(PART_BYTES);
        assert!(header.starts_with(&format!("{HEADER}{n}:")));
        for i in 0..n {
            assert!(kc.get(CODEX, &part_name("u:w", i)).is_some());
        }
        assert_eq!(kc.get(CODEX, &part_name("u:w", n)), None);
        assert_eq!(
            read(&Plain(&kc), CODEX, "u:w").unwrap().as_deref(),
            Some(value.as_str())
        );
    }
}

#[test]
fn every_part_is_written_before_the_header() {
    let kc = FakeKeychain::new();
    write(&Plain(&kc), CODEX, "u:w", &fake_value(5_000)).unwrap();
    let writes: Vec<String> = kc
        .calls()
        .into_iter()
        .filter(|c| c.starts_with("write"))
        .collect();
    assert_eq!(
        writes.last().map(String::as_str),
        Some("write Notchling Codex/u:w")
    );
    assert_eq!(writes.len(), 6);
}

#[test]
fn a_short_value_stays_one_item_the_swift_way() {
    let kc = FakeKeychain::new();
    write(&Plain(&kc), CODEX, "u:w", "short").unwrap();
    assert_eq!(kc.get(CODEX, "u:w").as_deref(), Some("short"));
    assert_eq!(kc.get(CODEX, &part_name("u:w", 0)), None);
}

#[test]
fn a_one_item_value_the_swift_app_wrote_is_read_as_is() {
    let swift = fake_value(3_000);
    let kc = FakeKeychain::new().with(CODEX, "u:w", &swift);
    assert_eq!(
        read(&Plain(&kc), CODEX, "u:w").unwrap().as_deref(),
        Some(swift.as_str())
    );
}

#[test]
fn a_damaged_or_missing_part_is_an_error_never_a_wrong_value() {
    let kc = FakeKeychain::new();
    write(&Plain(&kc), CODEX, "u:w", &fake_value(5_000)).unwrap();
    let part = kc.get(CODEX, &part_name("u:w", 1)).unwrap();
    let changed = format!("QUFB{}", &part[4..]);
    kc.write(CODEX, &part_name("u:w", 1), &changed).unwrap();
    assert_eq!(read(&Plain(&kc), CODEX, "u:w"), Err(KeychainError::Damaged));
    kc.delete(CODEX, &part_name("u:w", 1)).unwrap();
    assert_eq!(read(&Plain(&kc), CODEX, "u:w"), Err(KeychainError::Damaged));
}

#[test]
fn a_shorter_value_removes_the_parts_a_longer_one_left() {
    let kc = FakeKeychain::new();
    write(&Plain(&kc), CODEX, "u:w", &fake_value(8_000)).unwrap();
    write(&Plain(&kc), CODEX, "u:w", &fake_value(3_000)).unwrap();
    assert!(kc.get(CODEX, &part_name("u:w", 2)).is_some());
    for i in 3..8 {
        assert_eq!(kc.get(CODEX, &part_name("u:w", i)), None);
    }
    write(&Plain(&kc), CODEX, "u:w", "short").unwrap();
    assert_eq!(kc.get(CODEX, &part_name("u:w", 0)), None);
    assert_eq!(
        read(&Plain(&kc), CODEX, "u:w").unwrap().as_deref(),
        Some("short")
    );
}

#[test]
fn delete_removes_the_header_and_every_part() {
    let kc = FakeKeychain::new();
    write(&Plain(&kc), CODEX, "u:w", &fake_value(6_000)).unwrap();
    delete(&Plain(&kc), CODEX, "u:w").unwrap();
    assert_eq!(kc.get(CODEX, "u:w"), None);
    for i in 0..8 {
        assert_eq!(kc.get(CODEX, &part_name("u:w", i)), None);
    }
}

#[test]
fn a_delete_that_fails_keeps_the_header_so_a_second_try_finds_every_part() {
    let kc = FakeKeychain::new();
    write(&Plain(&kc), CODEX, "u:w", &fake_value(6_000)).unwrap();
    kc.fail_deletes(true);
    assert!(delete(&Checked(&kc), CODEX, "u:w").is_err());
    let tried = kc
        .calls()
        .iter()
        .filter(|c| c.starts_with("delete "))
        .count();
    assert!(tried >= 6, "every part is tried: {tried}");
    assert!(kc.get(CODEX, "u:w").is_some());
    kc.fail_deletes(false);
    delete(&Checked(&kc), CODEX, "u:w").unwrap();
    assert_eq!(kc.get(CODEX, "u:w"), None);
    for i in 0..8 {
        assert_eq!(kc.get(CODEX, &part_name("u:w", i)), None);
    }
    delete(&Checked(&kc), CODEX, "u:w").unwrap();
}

#[test]
fn one_part_that_stays_behind_is_repaired_by_a_write_and_removed_by_a_second_try() {
    for stuck in [0, 2, 4] {
        let kc = FakeKeychain::new();
        let value = fake_value(5_000);
        write(&Plain(&kc), CODEX, "u:w", &value).unwrap();
        let part = part_name("u:w", stuck);
        kc.fail_delete_of(Some(&part));
        assert!(delete(&Checked(&kc), CODEX, "u:w").is_err());
        assert!(kc.get(CODEX, &part).is_some());
        assert_eq!(read(&Plain(&kc), CODEX, "u:w"), Err(KeychainError::Damaged));

        write(&Plain(&kc), CODEX, "u:w", &value).unwrap();
        assert_eq!(
            read(&Plain(&kc), CODEX, "u:w").unwrap().as_deref(),
            Some(value.as_str())
        );

        assert!(delete(&Checked(&kc), CODEX, "u:w").is_err());
        kc.fail_delete_of(None);
        delete(&Checked(&kc), CODEX, "u:w").unwrap();
        assert_eq!(kc.get(CODEX, "u:w"), None);
        for i in 0..5 {
            assert_eq!(kc.get(CODEX, &part_name("u:w", i)), None);
        }
    }
}

#[test]
fn items_other_tools_read_are_never_split() {
    let kc = FakeKeychain::new();
    for (service, account) in [
        ("gemini", "antigravity"),
        ("Claude Code-credentials", "me"),
        ("Claude Code-credentials-0123abcd", "me"),
    ] {
        assert_eq!(
            write(&Plain(&kc), service, account, &fake_value(5_000)),
            Err(KeychainError::TooLong)
        );
        assert_eq!(kc.get(service, account), None);
        assert_eq!(kc.get(service, &part_name(account, 0)), None);
    }
    let odd = format!("{HEADER}1:{}", "0".repeat(64));
    let kc = FakeKeychain::new().with("gemini", "antigravity", &odd);
    assert_eq!(
        read(&Plain(&kc), "gemini", "antigravity").unwrap(),
        Some(odd)
    );
}

#[test]
fn every_line_written_stays_under_the_cap() {
    let chain = Arc::new(MemoryKeychain::new());
    let keys = Keys {
        runner: chain.clone(),
        user: "me".into(),
    };
    let value = format!("{{\"blob\":\"{}\"}}", fake_value(8_000));
    keys.write("Notchling Accounts", "a1:o1", &value).unwrap();
    assert_eq!(
        keys.read_text("Notchling Accounts", "a1:o1")
            .unwrap()
            .map(|s| s.expose().to_string()),
        Some(value.clone())
    );
    assert!(chain
        .calls()
        .iter()
        .all(|args| !args.join(" ").contains("FAKE")));
    keys.delete("Notchling Accounts", "a1:o1").unwrap();
    assert!(chain.names().is_empty());
    assert_eq!(
        keys.write("Claude Code-credentials", "me", &value),
        Err(KeychainError::TooLong)
    );
}

#[test]
fn the_own_services_are_the_stores_saved_copies() {
    assert!(is_own(crate::accounts::codex::store::SERVICE));
    assert!(is_own(crate::accounts::antigravity::store::SERVICE));
    assert!(is_own(crate::accounts::claude::SAVED_SERVICE));
    assert!(!is_own(crate::accounts::claude::LIVE_SERVICE));
    assert!(!is_own(crate::accounts::antigravity::store::LIVE_SERVICE));
    assert!(!is_own(crate::vault::store::SERVICE));
}

#[test]
fn a_failed_codex_rotation_leaves_the_previous_parts_readable() {
    struct Interrupted(FakeKeychain);
    impl Items for Interrupted {
        fn get(&self, service: &str, name: &str) -> Result<Option<String>, KeychainError> {
            Plain(&self.0).get(service, name)
        }

        fn put(&self, service: &str, name: &str, value: &str) -> Result<(), KeychainError> {
            if name == "login" {
                return Err(KeychainError::NotStored);
            }
            Plain(&self.0).put(service, name, value)
        }

        fn remove(&self, service: &str, name: &str) -> Result<bool, KeychainError> {
            Plain(&self.0).remove(service, name)
        }
    }

    let items = Interrupted(FakeKeychain::new());
    let first = fake_value(5000);
    let next = format!("other-{first}");
    for (old, new) in [(&first, &next), (&next, &first)] {
        rotate_codex(&Plain(&items.0), "login", old).unwrap();
        assert!(rotate_codex(&items, "login", new).is_err());
        assert!(read(&items, CODEX, "login").unwrap().as_ref() == Some(old));
        let stored = (0..2 * MAX_PARTS)
            .filter(|i| {
                matches!(
                    Plain(&items.0).get(CODEX, &part_name("login", *i)),
                    Ok(Some(_))
                )
            })
            .count();
        assert_eq!(stored, old.len().div_ceil(PART_BYTES));
    }
}

#[test]
fn a_header_that_landed_with_an_error_keeps_the_parts_it_names() {
    struct Landed(
        FakeKeychain,
        std::sync::atomic::AtomicBool,
        std::sync::atomic::AtomicBool,
    );
    impl Items for Landed {
        fn get(&self, service: &str, name: &str) -> Result<Option<String>, KeychainError> {
            if name == "login" && self.1.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(KeychainError::Run("locked".into()));
            }
            Plain(&self.0).get(service, name)
        }

        fn put(&self, service: &str, name: &str, value: &str) -> Result<(), KeychainError> {
            Plain(&self.0).put(service, name, value)?;
            if name == "login" {
                if self.2.load(std::sync::atomic::Ordering::SeqCst) {
                    self.1.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                return Err(KeychainError::Run("timed out".into()));
            }
            Ok(())
        }

        fn remove(&self, service: &str, name: &str) -> Result<bool, KeychainError> {
            Plain(&self.0).remove(service, name)
        }
    }

    let items = Landed(FakeKeychain::new(), false.into(), false.into());
    let first = fake_value(5000);
    let next = format!("other-{first}");
    rotate_codex(&Plain(&items.0), "login", &first).unwrap();
    for new in [&next, &first] {
        assert_eq!(rotate_codex(&items, "login", new), Ok(()));
        assert!(read(&items, CODEX, "login").unwrap().as_ref() == Some(new));
        let stored = (0..2 * MAX_PARTS)
            .filter(|i| {
                matches!(
                    Plain(&items.0).get(CODEX, &part_name("login", *i)),
                    Ok(Some(_))
                )
            })
            .count();
        assert_eq!(stored, new.len().div_ceil(PART_BYTES));
    }
    items.2.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(rotate_codex(&items, "login", &next).is_err());
    assert!(items.1.load(std::sync::atomic::Ordering::SeqCst));
    items.1.store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(
        read(&items, CODEX, "login").unwrap().as_ref() == Some(&next),
        "the header landed and could not be read back: its parts stay"
    );
}
