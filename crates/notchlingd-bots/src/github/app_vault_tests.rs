use crate::event_assert::results;
use crate::github_app_ops::KeyVault;
use crate::github_app_vault::{key_in_org, release_for, same_org, RealKeyVault};
use crate::vault_ops::tests::setup;
use zeroize::Zeroizing;

const PEM: &str =
    "-----BEGIN RSA PRIVATE KEY-----\nFAKEAPPKEYonlyforthistest\n-----END RSA PRIVATE KEY-----\n";

#[test]
fn the_key_is_scoped_to_its_organization_and_every_release_is_audited() {
    let s = setup("gh-app-vault", true);
    let vault = RealKeyVault::new(s.ops.clone());
    let entry = "github-acme-app-key";
    assert!(vault.ready());
    vault
        .save("acme", entry, &Zeroizing::new(PEM.into()))
        .unwrap();
    assert_eq!(
        vault.save("acme", entry, &Zeroizing::new("other".into())),
        Err("exists".to_string())
    );
    assert!(vault.has("acme", entry));
    assert!(!vault.has("personal", entry));
    assert!(vault.read("personal", entry).is_err());
    assert!(vault.remove("personal", entry).is_err());
    assert!(results(&s.sink, "vault.secret_used").is_empty());
    assert_eq!(vault.read("acme", entry).unwrap().as_str(), PEM);
    assert_eq!(results(&s.sink, "vault.secret_used"), ["given"]);
    let said = format!("{:?}", s.sink.events());
    assert!(said.contains("vault.secret_used"));
    assert!(!said.contains("FAKEAPPKEY"));
    s.switch.set(false);
    assert!(!vault.ready());
    assert!(!vault.has("acme", entry));
}

#[test]
fn the_release_names_its_own_identity() {
    let who = release_for("acme");
    assert_eq!(who.node_name, "github-app-acme");
    assert_eq!(who.job, "github-app");
    assert_eq!(who.command, "github app installations --org acme");
    assert!(same_org(None, "personal"));
    assert!(same_org(Some("personal"), "personal"));
    assert!(!same_org(Some("acme"), "personal"));
    assert!(same_org(Some("acme"), "acme"));
    assert!(!same_org(None, "acme"));
}

#[test]
fn the_migration_key_counts_only_in_its_own_organization() {
    let s = setup("gh-app-vault-migrate", true);
    let vault = RealKeyVault::new(s.ops.clone());
    let name = crate::bots_publish::KEY_NAME;
    assert!(!key_in_org(&s.ops, "personal", name));
    vault
        .save("acme", name, &Zeroizing::new(PEM.into()))
        .unwrap();
    assert!(key_in_org(&s.ops, "acme", name));
    assert!(!key_in_org(&s.ops, "personal", name));
    assert!(!key_in_org(&s.ops, "other", name));
}
