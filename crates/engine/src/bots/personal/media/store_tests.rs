use super::sniff_tests::{jpeg, png};
use super::store::{MediaStore, Put};
use super::tempfile;
use super::thumbs::{CodePreviewer, Previewer};
use super::{Kind, MediaError, Origin, Provenance, Trust, CHUNK_MAX, DAY_MS, KEEP_DAYS};
use sha2::{Digest, Sha256};

fn store_in(dir: &std::path::Path, max: u64) -> MediaStore {
    MediaStore::open(dir.join("home/media"), dir.join("rows/bot.json"), max)
}

fn blobs(dir: &std::path::Path) -> usize {
    let mut n = 0;
    let root = dir.join("home/media/blobs");
    for d in std::fs::read_dir(root).into_iter().flatten().flatten() {
        n += std::fs::read_dir(d.path()).map(|r| r.count()).unwrap_or(0);
    }
    n
}

fn put<'a>(bytes: &'a [u8], name: &'a str, now: i64) -> Put<'a> {
    let mut p = Put::new(bytes, Origin::Owner, Trust::Owner, now);
    p.name = Some(name);
    p
}

#[test]
fn the_same_bytes_are_stored_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store_in(dir.path(), u64::MAX);
    let bytes = png(8, 8);
    let a = s.put(put(&bytes, "a.png", 1)).unwrap();
    let b = s.put(put(&bytes, "b.png", 2)).unwrap();
    assert!(a.new_blob);
    assert!(!b.new_blob);
    assert_ne!(a.item.id, b.item.id);
    assert_eq!(a.item.sha256, b.item.sha256);
    assert_eq!(blobs(dir.path()), 1);
    assert_eq!(s.used_bytes(), bytes.len() as u64);
    assert_eq!((a.item.width, a.item.height), (Some(8), Some(8)));
    s.remove(&a.item.id).unwrap();
    assert_eq!(blobs(dir.path()), 1);
    s.remove(&b.item.id).unwrap();
    assert_eq!(blobs(dir.path()), 0);
}

#[test]
fn a_file_whose_bytes_are_not_its_claimed_type_is_refused_and_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store_in(dir.path(), u64::MAX);
    let err = s.put(put(&jpeg(4, 4), "x.png", 1)).unwrap_err();
    assert_eq!(err.code(), "media_type_mismatch");
    let err = s.put(put(b"#!/bin/sh\n", "x.txt", 1)).unwrap_err();
    assert_eq!(err, MediaError::Executable);
    assert!(s.items().is_empty());
    assert_eq!(blobs(dir.path()), 0);
}

#[test]
fn over_the_cap_the_oldest_unpinned_item_goes() {
    let dir = tempfile::tempdir().unwrap();
    let one = png(4, 4);
    let two = png(5, 5);
    let three = png(6, 6);
    let max = (one.len() + two.len() + three.len() - 1) as u64;
    let mut s = store_in(dir.path(), max);
    let a = s.put(put(&one, "a.png", 1)).unwrap().item;
    let b = s.put(put(&two, "b.png", 2)).unwrap().item;
    s.pin(&a.id, true).unwrap();
    let c = s.put(put(&three, "c.png", 3)).unwrap();
    assert_eq!(c.evicted, vec![b.id.clone()]);
    assert!(s.get(&a.id).is_some());
    assert!(s.get(&b.id).is_none());
    assert_eq!(blobs(dir.path()), 2);
}

#[test]
fn when_everything_left_is_pinned_a_new_write_fails() {
    let dir = tempfile::tempdir().unwrap();
    let one = png(4, 4);
    let mut s = store_in(dir.path(), one.len() as u64);
    let a = s.put(put(&one, "a.png", 1)).unwrap().item;
    s.pin(&a.id, true).unwrap();
    assert_eq!(
        s.put(put(&png(9, 9), "b.png", 2)).unwrap_err(),
        MediaError::Full
    );
    assert_eq!(s.items().len(), 1);
    assert_eq!(blobs(dir.path()), 1);
}

#[test]
fn a_kind_cap_refuses_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store_in(dir.path(), u64::MAX);
    let mut big = b"%PDF-1.7\n".to_vec();
    big.resize((Kind::File.cap() + 1) as usize, b' ');
    let err = s.put(put(&big, "big.pdf", 1)).unwrap_err();
    assert_eq!(err.code(), "media_too_large");
}

#[test]
fn retention_keeps_pinned_and_held_items() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store_in(dir.path(), u64::MAX);
    let a = s.put(put(&png(3, 3), "a.png", 0)).unwrap().item;
    let b = s.put(put(&png(4, 4), "b.png", 0)).unwrap().item;
    let c = s.put(put(&png(5, 5), "c.png", 0)).unwrap().item;
    let d = s
        .put(put(&png(6, 6), "d.png", KEEP_DAYS * DAY_MS))
        .unwrap()
        .item;
    s.pin(&a.id, true).unwrap();
    s.hold(&b.id, "page:p1").unwrap();
    let gone = s.sweep(KEEP_DAYS * DAY_MS + 1).unwrap();
    assert_eq!(gone, vec![c.id.clone()]);
    assert!(s.get(&d.id).is_some());
    s.release(&b.id, "page:p1").unwrap();
    assert_eq!(s.sweep(KEEP_DAYS * DAY_MS + 1).unwrap(), vec![b.id]);
}

#[test]
fn rows_survive_a_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let id = {
        let mut s = store_in(dir.path(), u64::MAX);
        let mut p = put(b"hello", "  ../../etc/notes.txt", 1);
        p.caption = "line one\nline two";
        s.put(p).unwrap().item.id
    };
    let s = store_in(dir.path(), u64::MAX);
    let item = s.get(&id).unwrap();
    assert_eq!(item.name, "notes.txt");
    assert_eq!(item.caption, "line one line two");
    assert_eq!(s.read(&id).unwrap(), b"hello");
}

#[test]
fn a_chunked_fetch_resumes_and_its_hash_matches() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store_in(dir.path(), u64::MAX);
    let mut bytes = b"%PDF-1.7\n".to_vec();
    bytes.extend((0..(CHUNK_MAX as usize * 2 + 1234)).map(|n| (n % 251) as u8));
    let item = s.put(put(&bytes, "r.pdf", 1)).unwrap().item;
    let mut got = Vec::new();
    let first = s.read_chunk(&item.id, 0, CHUNK_MAX).unwrap();
    assert_eq!(first.total, bytes.len() as u64);
    assert!(!first.eof);
    got.extend(first.data);
    let mut offset = got.len() as u64;
    loop {
        let c = s.read_chunk(&item.id, offset, CHUNK_MAX).unwrap();
        assert_eq!(c.offset, offset);
        got.extend(&c.data);
        offset += c.data.len() as u64;
        if c.eof {
            assert_eq!(c.sha256, item.sha256);
            break;
        }
    }
    assert_eq!(got, bytes);
    assert_eq!(super::super::home::hex(&Sha256::digest(&got)), item.sha256);
    assert_eq!(
        s.read_chunk(&item.id, 0, CHUNK_MAX + 1).unwrap_err(),
        MediaError::ChunkTooLarge
    );
    assert_eq!(
        s.read_chunk(&item.id, bytes.len() as u64 + 1, 10)
            .unwrap_err(),
        MediaError::BadOffset
    );
}

#[test]
fn ai_generated_cannot_be_cleared() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store_in(dir.path(), u64::MAX);
    let bytes = png(7, 7);
    let mut p = Put::new(&bytes, Origin::Made, Trust::Bot, 1);
    p.ai_generated = true;
    let made = s.put(p).unwrap().item;
    let again = s.put(put(&bytes, "mine.png", 2)).unwrap().item;
    assert!(again.ai_generated);
    let small = png(3, 3);
    let mut copy = put(&small, "small.png", 3);
    copy.provenance = Provenance {
        parents: vec![made.id.clone()],
        ..Provenance::default()
    };
    assert!(s.put(copy).unwrap().item.ai_generated);
    let pinned = s.pin(&made.id, true).unwrap();
    assert!(pinned.ai_generated);
    let rows = std::fs::read_to_string(dir.path().join("rows/bot.json")).unwrap();
    assert!(rows.contains("\"aiGenerated\":true"));
    let stripped = rows.replace("\"aiGenerated\":true", "\"aiGeneratedX\":true");
    std::fs::write(dir.path().join("rows/bot.json"), stripped).unwrap();
    let mut broken = store_in(dir.path(), u64::MAX);
    assert!(broken.items().is_empty());
    assert_eq!(
        broken.put(put(&png(2, 2), "x.png", 9)).unwrap_err(),
        MediaError::Corrupt
    );
}

#[test]
fn a_tampered_row_cannot_point_outside_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store_in(dir.path(), u64::MAX);
    s.put(put(b"hello", "a.txt", 1)).unwrap();
    let rows = std::fs::read_to_string(dir.path().join("rows/bot.json")).unwrap();
    let sha = s.items()[0].sha256.clone();
    std::fs::write(
        dir.path().join("rows/bot.json"),
        rows.replace(&sha, "../../../../etc/passwd"),
    )
    .unwrap();
    assert!(store_in(dir.path(), u64::MAX).items().is_empty());
}

#[test]
fn the_log_line_has_no_name_path_or_hash() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store_in(dir.path(), u64::MAX);
    let item = s.put(put(&png(4, 4), "secret-plan.png", 1)).unwrap().item;
    let line = item.log_line();
    assert!(!line.contains("secret-plan"));
    assert!(!line.contains(&item.sha256));
    assert!(!line.contains("blobs"));
    assert!(line.contains(&item.id));
}

#[test]
fn previews_are_written_once_per_blob() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = store_in(dir.path(), u64::MAX);
    let bytes = png(2000, 1000);
    let item = s.put(put(&bytes, "big.png", 1)).unwrap().item;
    let preview = CodePreviewer.preview(item.kind, &item.mime, &bytes);
    let item = s.set_preview(&item.id, &preview).unwrap();
    assert_eq!(item.thumbs, vec![256, 1024]);
    assert_eq!(item.thumb_id(), Some(format!("{}.256", item.id)));
    let (size, webp) = s.thumb(&item.id, None).unwrap();
    assert_eq!(size, 256);
    assert!(webp.starts_with(b"RIFF"));
    let twin = s.put(put(&bytes, "twin.png", 2)).unwrap().item;
    assert_eq!(twin.thumbs, vec![256, 1024]);
}

#[test]
fn setting_media_twice_leaves_only_the_last_markers() {
    let once = super::with_markers("look", "assistant", &["m1".to_string()]);
    let twice = super::with_markers(&once, "assistant", &["m2".to_string()]);
    assert_eq!(
        twice,
        format!("look\n\n{}", super::marker("assistant", "m2"))
    );
    assert_eq!(
        super::markers(&twice),
        vec![("assistant".to_string(), "m2".to_string())]
    );
    assert_eq!(super::with_markers(&twice, "assistant", &[]), "look");
    assert_eq!(
        super::with_markers(&once, "assistant", &["m1".to_string()]),
        once
    );
}

#[cfg(unix)]
#[test]
fn a_blob_or_thumb_behind_a_symlinked_folder_or_file_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut store = MediaStore::open(dir.join("media"), dir.join("rows.json"), 1 << 30);
    let done = store
        .put(Put::new(&png(8, 8), Origin::Owner, Trust::Owner, 1))
        .expect("put");
    let id = done.item.id.clone();
    assert!(store.read_chunk(&id, 0, 16).is_ok());
    let sha = done.item.sha256.clone();
    let shard = dir.join("media").join("blobs").join(&sha[..2]);
    let elsewhere = dir.join("elsewhere");
    std::fs::rename(&shard, &elsewhere).expect("move");
    std::os::unix::fs::symlink(&elsewhere, &shard).expect("link folder");
    assert_eq!(
        store.read_chunk(&id, 0, 16).map(|_| ()),
        Err(MediaError::NotRegular)
    );
    std::fs::remove_file(&shard).expect("unlink");
    std::fs::create_dir_all(&shard).expect("shard");
    std::os::unix::fs::symlink(elsewhere.join(&sha), shard.join(&sha)).expect("link file");
    assert_eq!(
        store.read_chunk(&id, 0, 16).map(|_| ()),
        Err(MediaError::NotRegular)
    );
    let outside = super::store::open_inside(&dir.join("media"), &dir.join("rows.json"));
    assert_eq!(outside.map(|_| ()), Err(MediaError::NotRegular));
}

#[test]
fn markers_name_media_once_and_skip_what_is_not_an_id() {
    let text = format!(
        "look {} and {} {} [notchling-media ../x] [notchling-media a/b c] [notchling-media late",
        super::marker("assistant", "m1"),
        super::marker("assistant", "m2"),
        super::marker("assistant", "m1"),
    );
    assert_eq!(
        super::markers(&text),
        vec![
            ("assistant".to_string(), "m1".to_string()),
            ("assistant".to_string(), "m2".to_string()),
        ]
    );
    assert!(super::markers("plain").is_empty());
}
