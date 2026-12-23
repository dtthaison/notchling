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
    let text = "# a note\nAPI_KEY=fixture-value\nNO_VALUE=\nQKFTRTY0ZML4=\n\nhost: fixture.example\nloose\r\n";
    let masked = mask_values(text);
    assert_eq!(
        masked,
        "# a note\nAPI_KEY=••••••••\nNO_VALUE=\n••••••••\n\nhost:••••••••\n••••••••\r\n"
    );
    assert!(!masked.contains("fixture"));
}

#[test]
fn key_bodies_are_masked_whole_even_when_a_line_ends_in_padding() {
    let pem = "-----BEGIN PRIVATE KEY-----\nAbCdFIXTUREbody+/xyz\nQkFTRTY0Zml4dHVyZQ==\n-----END PRIVATE KEY-----\n";
    let shown = masked(Path::new("tls.key"), pem);
    assert_eq!(
        shown,
        "-----BEGIN PRIVATE KEY-----\n••••••••\n••••••••\n-----END PRIVATE KEY-----\n"
    );
    let bare = masked(Path::new("id_ed25519"), "QkFTRTY0Zml4dHVyZQ=\nFIXTURE:x\n");
    assert_eq!(bare, "••••••••\n••••••••\n");
    let env = "API_KEY=fixture\nQkFTRTY0Zml4dHVyZQ==\nAbCdEfFIXTURE=\nEMPTY=\n-----BEGIN CERT-----\nZml4dHVyZQ=\n-----END CERT-----\nNEXT=fixture\n";
    let shown = masked(Path::new(".env"), env);
    assert_eq!(
        shown,
        "API_KEY=••••••••\n••••••••\n••••••••\n••••••••\n-----BEGIN CERT-----\n••••••••\n-----END CERT-----\nNEXT=••••••••\n"
    );
    assert!(!shown.to_ascii_lowercase().contains("fixture"));
    assert!(!shown.contains("Zml4"));
}

#[test]
fn an_armor_line_carrying_key_text_is_masked() {
    let text = "-----BEGIN PRIVATE KEY-----QkFTRTY0Zml4dHVyZQ\n-----BEGIN CERT----- Zml4dHVyZQ\n-----END RSA PRIVATE KEY-----\n";
    let shown = masked(Path::new(".env"), text);
    assert_eq!(shown, "••••••••\n••••••••\n-----END RSA PRIVATE KEY-----\n");
    assert!(!shown.contains("Zml4"));
}

#[cfg(unix)]
#[test]
fn a_link_with_a_secret_name_to_a_plain_target_opens_secret() {
    let dir = folder("secret-link");
    let real = dir.join("prod.txt");
    fs::write(&real, "A=1\n").unwrap();
    let link = dir.join(".env");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert!(open(&link).unwrap().secret);
    assert!(!open(&real).unwrap().secret);
    let named = dir.join("notes.txt");
    let key = dir.join("id_rsa");
    fs::write(&key, "k\n").unwrap();
    std::os::unix::fs::symlink(&key, &named).unwrap();
    assert!(open(&named).unwrap().secret);
}

#[test]
fn a_draft_lives_in_the_data_folder_and_never_beside_the_file() {
    let dir = folder("draft");
    let work = dir.join("work");
    let data = dir.join("data");
    fs::create_dir_all(&work).unwrap();
    let file = work.join(".env");
    fs::write(&file, "A=1\n").unwrap();
    assert_eq!(load_draft(&data, &file), None);
    save_draft(&data, &file, "A=2\n").unwrap();
    assert_eq!(load_draft(&data, &file).as_deref(), Some("A=2\n"));
    assert_eq!(fs::read_dir(&work).unwrap().count(), 1);
    let path = draft_path(&data, &file);
    assert!(path.starts_with(&data));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    assert_eq!(load_draft(&data, &work.join("other.env")), None);
    drop_draft(&data, &file);
    assert_eq!(load_draft(&data, &file), None);
}

#[cfg(unix)]
#[test]
fn a_save_through_a_symlink_writes_the_target_and_keeps_the_link() {
    let dir = folder("link");
    let real = dir.join("shared.env");
    fs::write(&real, "A=1\n").unwrap();
    let link = dir.join(".env");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let opened = open(&link).unwrap();
    let saved = save(&link, "A=2\n", &opened.stamp, Overwrite::IfUnchanged).unwrap();
    assert!(matches!(saved, Saved::Saved(_)));
    assert!(fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(fs::read_to_string(&real).unwrap(), "A=2\n");
    assert_eq!(fs::read_to_string(&link).unwrap(), "A=2\n");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
}

#[test]
fn a_change_just_before_the_rename_is_not_overwritten() {
    let dir = folder("race");
    let path = dir.join("notes.txt");
    fs::write(&path, "one\n").unwrap();
    let opened = open(&path).unwrap();
    let saved = save_with(
        &path,
        "mine\n",
        &opened.stamp,
        Overwrite::IfUnchanged,
        || fs::write(&path, "two\n").unwrap(),
    )
    .unwrap();
    assert_eq!(saved, Saved::ChangedOutside);
    assert_eq!(fs::read_to_string(&path).unwrap(), "two\n");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
}

#[test]
fn a_file_grown_past_the_cap_counts_as_changed_and_is_not_stamped() {
    let dir = folder("grown");
    let path = dir.join("log.txt");
    fs::write(&path, "a").unwrap();
    let opened = open(&path).unwrap();
    fs::write(&path, vec![b'a'; (MAX_BYTES + 1) as usize]).unwrap();
    assert!(changed_since(&path, &opened.stamp));
    assert_eq!(stamp_of(&path), None);
    let too_big = "a".repeat((MAX_BYTES + 1) as usize);
    assert_eq!(
        save(&path, &too_big, &opened.stamp, Overwrite::Anyway),
        Err(Failed::TooBig)
    );
}

#[cfg(target_os = "macos")]
#[test]
fn the_save_keeps_extended_attributes() {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let dir = folder("xattr");
    let path = dir.join("tagged.txt");
    fs::write(&path, "a\n").unwrap();
    let c_path = CString::new(path.as_os_str().as_bytes()).unwrap();
    let name = CString::new("com.notchling.test").unwrap();
    let value = b"kept";
    let set = unsafe {
        libc::setxattr(
            c_path.as_ptr(),
            name.as_ptr(),
            value.as_ptr().cast(),
            value.len(),
            0,
            0,
        )
    };
    assert_eq!(set, 0);
    let opened = open(&path).unwrap();
    save(&path, "b\n", &opened.stamp, Overwrite::IfUnchanged).unwrap();
    let mut buf = [0u8; 16];
    let got = unsafe {
        libc::getxattr(
            c_path.as_ptr(),
            name.as_ptr(),
            buf.as_mut_ptr().cast(),
            buf.len(),
            0,
            0,
        )
    };
    assert_eq!(got, 4);
    assert_eq!(&buf[..4], b"kept");
    assert_eq!(fs::read_to_string(&path).unwrap(), "b\n");
}

#[cfg(unix)]
#[test]
fn a_read_only_file_saves_and_stays_read_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = folder("readonly");
    let path = dir.join("locked.txt");
    fs::write(&path, "a\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    let opened = open(&path).unwrap();
    save(&path, "b\n", &opened.stamp, Overwrite::IfUnchanged).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "b\n");
    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o444);
}
