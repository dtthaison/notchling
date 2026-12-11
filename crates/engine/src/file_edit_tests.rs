use super::*;
use crate::test_tmp::sweep_at_exit;
use std::path::PathBuf;

fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nl-file-edit-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    sweep_at_exit(dir)
}

#[test]
fn an_edit_saves_and_reads_back() {
    let dir = folder("round");
    let path = dir.join("config.toml");
    fs::write(&path, "a = 1\n").unwrap();
    let opened = open(&path).unwrap();
    assert_eq!(opened.text, "a = 1\n");
    assert!(!opened.secret);
    let saved = save(&path, "a = 2\n", &opened.stamp, Overwrite::IfUnchanged).unwrap();
    let Saved::Saved(stamp) = saved else {
        panic!("not saved")
    };
    let again = open(&path).unwrap();
    assert_eq!(again.text, "a = 2\n");
    assert_eq!(again.stamp.hash, stamp.hash);
    assert_eq!(again.stamp.len, stamp.len);
    let leftovers: Vec<_> = fs::read_dir(&dir).unwrap().flatten().collect();
    assert_eq!(leftovers.len(), 1);
}

#[test]
fn a_change_outside_is_not_overwritten_unless_asked() {
    let dir = folder("outside");
    let path = dir.join("notes.txt");
    fs::write(&path, "one\n").unwrap();
    let opened = open(&path).unwrap();
    fs::write(&path, "two\n").unwrap();
    assert!(changed_since(&path, &opened.stamp));
    let saved = save(&path, "mine\n", &opened.stamp, Overwrite::IfUnchanged).unwrap();
    assert_eq!(saved, Saved::ChangedOutside);
    assert_eq!(fs::read_to_string(&path).unwrap(), "two\n");
    let forced = save(&path, "mine\n", &opened.stamp, Overwrite::Anyway).unwrap();
    assert!(matches!(forced, Saved::Saved(_)));
    assert_eq!(fs::read_to_string(&path).unwrap(), "mine\n");
}

#[test]
fn a_deleted_file_counts_as_changed() {
    let dir = folder("gone");
    let path = dir.join("gone.txt");
    fs::write(&path, "x").unwrap();
    let opened = open(&path).unwrap();
    fs::remove_file(&path).unwrap();
    let saved = save(&path, "y", &opened.stamp, Overwrite::IfUnchanged).unwrap();
    assert_eq!(saved, Saved::ChangedOutside);
}

#[cfg(unix)]
#[test]
fn the_save_keeps_the_mode() {
    use std::os::unix::fs::PermissionsExt;
    let dir = folder("mode");
    let path = dir.join("run.sh");
    fs::write(&path, "echo a\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o751)).unwrap();
    let opened = open(&path).unwrap();
    save(&path, "echo b\n", &opened.stamp, Overwrite::IfUnchanged).unwrap();
    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o751);
    assert_eq!(fs::read_to_string(&path).unwrap(), "echo b\n");
}

#[test]
fn big_binary_and_folders_are_refused() {
    let dir = folder("refuse");
    let big = dir.join("big.txt");
    fs::write(&big, vec![b'a'; (MAX_BYTES + 1) as usize]).unwrap();
    assert_eq!(open(&big), Err(Refused::TooBig(MAX_BYTES + 1)));
    let bin = dir.join("blob.bin");
    fs::write(&bin, [0x89, b'P', 0, 1, 2]).unwrap();
    assert_eq!(open(&bin), Err(Refused::Binary));
    let latin = dir.join("latin.txt");
    fs::write(&latin, [b'c', 0xe9, b'\n']).unwrap();
    assert_eq!(open(&latin), Err(Refused::Binary));
    assert_eq!(open(&dir), Err(Refused::Folder));
    assert_eq!(open(&dir.join("none.txt")), Err(Refused::Missing));
    let path = dir.join("ok.txt");
    fs::write(&path, "ok").unwrap();
    let opened = open(&path).unwrap();
    let too_big = "a".repeat((MAX_BYTES + 1) as usize);
    assert!(save(&path, &too_big, &opened.stamp, Overwrite::Anyway).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "ok");
}

#[test]
fn secret_names_are_known() {
    for name in [
        ".env",
        ".env.local",
        ".ENV.production",
        "prod.env",
        "server.pem",
        "tls.key",
        "id_ed25519",
        "aws_credentials",
        "client_secret.json",
        "db-password.txt",
        ".npmrc",
    ] {
        assert!(is_secret(Path::new(name)), "{name}");
    }
    for name in [
        "main.rs",
        "README.md",
        "environment.ts",
        "keys.rs",
        "pem.md",
    ] {
        assert!(!is_secret(Path::new(name)), "{name}");
    }
}

#[test]
fn a_secret_file_opens_marked_secret() {
    let dir = folder("secret");
    let path = dir.join(".env");
    fs::write(&path, "API_KEY=fixture-value\n").unwrap();
    assert!(open(&path).unwrap().secret);
}

#[test]
fn masking_hides_values_and_keeps_keys_and_comments() {
    let text = "# a note\nAPI_KEY=fixture-value\nEMPTY=\n\nhost: fixture.example\nloose\r\n";
    let masked = mask_values(text);
    assert_eq!(
        masked,
        "# a note\nAPI_KEY=••••••••\nEMPTY=\n\nhost:••••••••\n••••••••\r\n"
    );
    assert!(!masked.contains("fixture"));
}
