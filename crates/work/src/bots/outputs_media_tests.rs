use super::outputs::{Extra, NewOutput, OutputError, OutputQuery, OutputStore, Trust};
use super::outputs_keep::{Keep, DAY_MS};
use super::outputs_media::{probe, Meta, Thumbnailer, PREVIEW_EDGE};
use super::outputs_scan::{sniff, Class, IMAGE_CAP, VIDEO_CAP};
use super::store::BotStore;
use rusqlite::params;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_dir() -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("nl-out-media-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn rig() -> (BotStore, OutputStore, PathBuf) {
    let dir = temp_dir();
    (BotStore::in_memory_for_tests(), OutputStore::new(&dir), dir)
}

fn new<'a>(kind: &'a str, mime: &'a str, run: &'a str, at: i64) -> NewOutput<'a> {
    NewOutput {
        kind,
        mime,
        run,
        item: None,
        bot: "builder",
        project: "p1",
        trust: Trust::Bot,
        created_ms: at,
    }
}

fn png(w: u32, h: u32, tag: u8) -> Vec<u8> {
    let mut b = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13];
    b.extend_from_slice(b"IHDR");
    b.extend_from_slice(&w.to_be_bytes());
    b.extend_from_slice(&h.to_be_bytes());
    b.extend_from_slice(&[8, 6, 0, 0, 0, tag]);
    b
}

fn jpeg(w: u16, h: u16) -> Vec<u8> {
    let mut b = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 17, 8];
    b.extend_from_slice(&h.to_be_bytes());
    b.extend_from_slice(&w.to_be_bytes());
    b.extend_from_slice(&[3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
    b
}

fn mp4_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    b.extend_from_slice(kind);
    b.extend_from_slice(body);
    b
}

fn mp4(scale: u32, units: u32, w: u32, h: u32) -> Vec<u8> {
    let mut head = vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    head[0..4].copy_from_slice(&[0; 4]);
    let mut mvhd = vec![0u8; 4 + 8];
    mvhd.extend_from_slice(&scale.to_be_bytes());
    mvhd.extend_from_slice(&units.to_be_bytes());
    mvhd.extend_from_slice(&[0u8; 80]);
    let mut tkhd = vec![0u8; 76];
    tkhd.extend_from_slice(&(w << 16).to_be_bytes());
    tkhd.extend_from_slice(&(h << 16).to_be_bytes());
    let trak = mp4_box(b"trak", &mp4_box(b"tkhd", &tkhd));
    let mut moov = mp4_box(b"mvhd", &mvhd);
    moov.extend_from_slice(&trak);
    let mut out = mp4_box(b"ftyp", b"isom\0\0\0\0isom");
    out.extend_from_slice(&mp4_box(b"moov", &moov));
    out
}

struct FakeSips {
    edges: Mutex<Vec<u32>>,
    works: bool,
}

impl FakeSips {
    fn working() -> FakeSips {
        FakeSips {
            edges: Mutex::new(Vec::new()),
            works: true,
        }
    }
}

impl Thumbnailer for FakeSips {
    fn thumbnail(&self, from: &Path, to: &Path, edge: u32) -> bool {
        self.edges.lock().unwrap().push(edge);
        if !self.works || !from.is_file() {
            return false;
        }
        std::fs::write(to, jpeg(edge as u16, 100)).is_ok()
    }
}

fn add_item(store: &BotStore, id: &str, state: &str, closed: Option<i64>) {
    store
        .lock()
        .execute(
            "INSERT INTO work_items
                 (id, project, kind, title, state, priority, links, created_ms, updated_ms, closed_ms)
             VALUES (?1, 'p1', 'fix', 't', ?2, 'normal', '[]', 1, 1, ?3)",
            params![id, state, closed],
        )
        .unwrap();
}

#[test]
fn outputs_media_kinds_have_their_own_caps_and_check_their_bytes() {
    let (store, outputs, dir) = rig();
    assert_eq!(IMAGE_CAP, 10 * 1024 * 1024);
    assert_eq!(VIDEO_CAP, 200 * 1024 * 1024);
    let shot = png(800, 600, 1);
    let saved = outputs
        .save(
            &store,
            &new("image", "image/png", "r1", 1),
            &Extra::default(),
            &shot,
        )
        .unwrap();
    let row = store.output(saved.n).unwrap().unwrap();
    assert_eq!((row.width, row.height), (Some(800), Some(600)));
    assert_eq!(row.mime, "image/png");
    assert_eq!(outputs.read(&saved.sha).unwrap(), shot);
    let mut big = png(1, 1, 0);
    big.resize(IMAGE_CAP + 1, 0);
    assert_eq!(
        outputs
            .save(
                &store,
                &new("image", "image/png", "r2", 1),
                &Extra::default(),
                &big
            )
            .unwrap_err(),
        OutputError::TooBig
    );
    let mut clip = mp4(1000, 1, 1, 1);
    clip.resize(VIDEO_CAP + 1, 0);
    assert_eq!(
        outputs
            .save(
                &store,
                &new("video", "video/mp4", "r3", 1),
                &Extra::default(),
                &clip
            )
            .unwrap_err(),
        OutputError::TooBig
    );
    clip.truncate(VIDEO_CAP);
    assert!(outputs
        .save(
            &store,
            &new("video", "video/mp4", "r3", 1),
            &Extra::default(),
            &clip
        )
        .is_ok());
    assert_eq!(
        outputs
            .save(
                &store,
                &new("image", "image/png", "r4", 1),
                &Extra::default(),
                b"just words"
            )
            .unwrap_err(),
        OutputError::Shape
    );
    assert_eq!(
        outputs
            .save(
                &store,
                &new("image", "image/jpeg", "r4", 1),
                &Extra::default(),
                &shot
            )
            .unwrap_err(),
        OutputError::Shape
    );
    assert_eq!(
        outputs
            .save(
                &store,
                &new("report", "image/png", "r4", 1),
                &Extra::default(),
                &shot
            )
            .unwrap_err(),
        OutputError::Kind
    );
    assert_eq!(
        outputs
            .save(
                &store,
                &new("image", "text/plain", "r4", 1),
                &Extra::default(),
                b"words"
            )
            .unwrap_err(),
        OutputError::Kind
    );
    assert_eq!(
        outputs
            .save(
                &store,
                &new("video", "image/png", "r4", 1),
                &Extra::default(),
                &shot
            )
            .unwrap_err(),
        OutputError::Kind
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn outputs_media_probe_reads_sizes_and_the_length_of_a_clip() {
    assert_eq!(
        probe("image/png", &png(1170, 2532, 0)),
        Meta {
            width: Some(1170),
            height: Some(2532),
            duration_ms: None
        }
    );
    assert_eq!(probe("image/jpeg", &jpeg(640, 480)).width, Some(640));
    assert_eq!(probe("image/jpeg", &jpeg(640, 480)).height, Some(480));
    let clip = probe("video/mp4", &mp4(600, 1800, 1280, 720));
    assert_eq!(clip.duration_ms, Some(3000));
    assert_eq!((clip.width, clip.height), (Some(1280), Some(720)));
    assert_eq!(probe("image/png", b"short"), Meta::default());
    assert_eq!(probe("video/mp4", b"short"), Meta::default());
    assert_eq!(
        probe("video/webm", &[0x1a, 0x45, 0xdf, 0xa3]),
        Meta::default()
    );
    assert_eq!(sniff(Class::Video, &mp4(1, 1, 1, 1)), Some("video/mp4"));
    assert_eq!(
        sniff(Class::Video, &[0x1a, 0x45, 0xdf, 0xa3, 0]),
        Some("video/webm")
    );
    assert_eq!(
        sniff(Class::Image, b"RIFF\0\0\0\0WEBPVP8 "),
        Some("image/webp")
    );
    assert_eq!(sniff(Class::Image, b"GIF89a"), Some("image/gif"));
    assert_eq!(sniff(Class::Image, b"nothing"), None);
}

#[test]
fn outputs_media_a_clip_row_keeps_its_length() {
    let (store, outputs, dir) = rig();
    let saved = outputs
        .save(
            &store,
            &new("video", "video/mp4", "r1", 1),
            &Extra::default(),
            &mp4(1000, 4500, 390, 844),
        )
        .unwrap();
    let row = store.output(saved.n).unwrap().unwrap();
    assert_eq!(row.duration_ms, Some(4500));
    assert_eq!(row.kind, "video");
    assert!(!row.generated);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn outputs_media_a_big_picture_gets_a_preview_through_the_thumbnailer() {
    let (store, outputs, dir) = rig();
    let sips = FakeSips::working();
    let shot = outputs
        .save(
            &store,
            &new("image", "image/png", "r1", 1),
            &Extra {
                name: Some("home.png"),
                ..Extra::default()
            },
            &png(1170, 2532, 1),
        )
        .unwrap();
    let made = outputs.preview(&store, shot.n, &sips, 2).unwrap().unwrap();
    assert_eq!(*sips.edges.lock().unwrap(), vec![PREVIEW_EDGE]);
    let row = store.output(shot.n).unwrap().unwrap();
    assert_eq!(row.preview, Some(made.id()));
    let preview = store.output(made.n).unwrap().unwrap();
    assert!(preview.generated);
    assert_eq!(preview.mime, "image/jpeg");
    assert_eq!(preview.name.as_deref(), Some("home.png.preview"));
    assert_eq!(preview.run, "r1");
    assert!(preview.preview.is_none());
    assert_eq!(store.count_outputs_of_run("r1").unwrap(), 1);
    assert!(outputs.preview(&store, shot.n, &sips, 3).unwrap().is_none());
    assert_eq!(sips.edges.lock().unwrap().len(), 1);
    assert!(outputs.preview(&store, made.n, &sips, 3).unwrap().is_none());
    let leftovers: Vec<_> = std::fs::read_dir(outputs.dir())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with('.'))
        .collect();
    assert!(leftovers.is_empty());
    assert!(outputs.remove(&store, shot.n, 9).unwrap());
    assert!(store.output(made.n).unwrap().unwrap().removed());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn outputs_media_a_small_picture_or_a_failed_thumbnail_leaves_no_preview() {
    let (store, outputs, dir) = rig();
    let small = outputs
        .save(
            &store,
            &new("image", "image/png", "r1", 1),
            &Extra::default(),
            &png(200, 100, 1),
        )
        .unwrap();
    let sips = FakeSips::working();
    assert!(outputs
        .preview(&store, small.n, &sips, 2)
        .unwrap()
        .is_none());
    assert!(sips.edges.lock().unwrap().is_empty());
    let big = outputs
        .save(
            &store,
            &new("image", "image/png", "r1", 1),
            &Extra::default(),
            &png(2000, 2000, 2),
        )
        .unwrap();
    let broken = FakeSips {
        edges: Mutex::new(Vec::new()),
        works: false,
    };
    assert!(outputs
        .preview(&store, big.n, &broken, 2)
        .unwrap()
        .is_none());
    assert!(store.output(big.n).unwrap().unwrap().preview.is_none());
    let clip = outputs
        .save(
            &store,
            &new("video", "video/mp4", "r1", 1),
            &Extra::default(),
            &mp4(1000, 1000, 1920, 1080),
        )
        .unwrap();
    assert!(outputs.preview(&store, clip.n, &sips, 2).unwrap().is_none());
    assert!(sips.edges.lock().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn outputs_media_images_go_after_14_days_videos_after_7_and_reports_after_30() {
    let (store, outputs, dir) = rig();
    let now = 100 * DAY_MS;
    let put = |kind: &str, mime: &str, run: &str, bytes: &[u8], age: i64| {
        outputs
            .save(
                &store,
                &new(kind, mime, run, now - age * DAY_MS),
                &Extra::default(),
                bytes,
            )
            .unwrap()
    };
    let shot_new = put("image", "image/png", "a", &png(10, 10, 1), 13);
    let shot_old = put("image", "image/png", "b", &png(10, 10, 2), 15);
    let clip_new = put("video", "video/mp4", "c", &mp4(1, 1, 1, 1), 6);
    let clip_old = put("video", "video/mp4", "d", &mp4(2, 2, 2, 2), 8);
    let note_mid = put("report", "text/markdown", "e", b"twenty days", 20);
    let note_old = put("report", "text/markdown", "f", b"thirty one days", 31);
    let swept = outputs.sweep(&store, now, &Keep::standard()).unwrap();
    assert_eq!(swept.expired, 3);
    let gone = |n: i64| store.output(n).unwrap().unwrap().removed();
    assert!(!gone(shot_new.n) && gone(shot_old.n));
    assert!(!gone(clip_new.n) && gone(clip_old.n));
    assert!(!gone(note_mid.n) && gone(note_old.n));
    assert!(outputs.read(&shot_new.sha).is_ok());
    assert!(outputs.read(&shot_old.sha).is_err());
    let standard = Keep::standard();
    assert_eq!(standard.image_ms, 14 * DAY_MS);
    assert_eq!(standard.video_ms, 7 * DAY_MS);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn outputs_media_retention_of_a_closed_item_counts_from_its_close() {
    let (store, outputs, dir) = rig();
    let now = 100 * DAY_MS;
    add_item(&store, "w-1", "done", Some(now - 8 * DAY_MS));
    add_item(&store, "w-2", "building", None);
    let mut done = new("video", "video/mp4", "r1", 1);
    done.item = Some("w-1");
    let mut open = new("video", "video/mp4", "r2", 1);
    open.item = Some("w-2");
    let a = outputs
        .save(&store, &done, &Extra::default(), &mp4(1, 1, 1, 1))
        .unwrap();
    let b = outputs
        .save(&store, &open, &Extra::default(), &mp4(2, 2, 2, 2))
        .unwrap();
    outputs.sweep(&store, now, &Keep::standard()).unwrap();
    assert!(store.output(a.n).unwrap().unwrap().removed());
    assert!(!store.output(b.n).unwrap().unwrap().removed());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn outputs_media_a_pinned_row_and_its_preview_outlive_retention_and_quota() {
    let (store, outputs, dir) = rig();
    let sips = FakeSips::working();
    let now = 100 * DAY_MS;
    let shot = outputs
        .save(
            &store,
            &new("image", "image/png", "r1", now - 40 * DAY_MS),
            &Extra::default(),
            &png(1170, 2532, 1),
        )
        .unwrap();
    let made = outputs
        .preview(&store, shot.n, &sips, now - 40 * DAY_MS)
        .unwrap()
        .unwrap();
    let clip = outputs
        .save(
            &store,
            &new("video", "video/mp4", "r2", now - 40 * DAY_MS),
            &Extra::default(),
            &mp4(1, 1, 1, 1),
        )
        .unwrap();
    store.set_output_pinned(shot.n, true).unwrap();
    store.set_output_pinned(clip.n, true).unwrap();
    let keep = Keep {
        project_quota: 1,
        total_quota: 1,
        ..Keep::standard()
    };
    let swept = outputs.sweep(&store, now, &keep).unwrap();
    assert_eq!((swept.expired, swept.trimmed), (0, 0));
    for n in [shot.n, made.n, clip.n] {
        assert!(!store.output(n).unwrap().unwrap().removed());
    }
    store.set_output_pinned(shot.n, false).unwrap();
    outputs.sweep(&store, now, &Keep::standard()).unwrap();
    assert!(store.output(shot.n).unwrap().unwrap().removed());
    assert!(store.output(made.n).unwrap().unwrap().removed());
    assert!(!store.output(clip.n).unwrap().unwrap().removed());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn outputs_media_a_blob_still_named_by_a_live_row_stays_after_an_expiry() {
    let (store, outputs, dir) = rig();
    let now = 100 * DAY_MS;
    let bytes = png(10, 10, 7);
    let old = outputs
        .save(
            &store,
            &new("image", "image/png", "r1", now - 20 * DAY_MS),
            &Extra::default(),
            &bytes,
        )
        .unwrap();
    let young = outputs
        .save(
            &store,
            &new("image", "image/png", "r2", now - DAY_MS),
            &Extra::default(),
            &bytes,
        )
        .unwrap();
    assert_eq!(old.sha, young.sha);
    let swept = outputs.sweep(&store, now, &Keep::standard()).unwrap();
    assert_eq!(swept.expired, 1);
    assert!(store.output(old.n).unwrap().unwrap().removed());
    assert!(outputs.read(&young.sha).is_ok());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn outputs_media_quota_counts_pictures_and_clips_with_the_rest() {
    let (store, outputs, dir) = rig();
    let a = png(10, 10, 1);
    let b = png(10, 10, 2);
    let first = outputs
        .save(
            &store,
            &new("image", "image/png", "r1", 1),
            &Extra::default(),
            &a,
        )
        .unwrap();
    let second = outputs
        .save(
            &store,
            &new("image", "image/png", "r2", 2),
            &Extra::default(),
            &b,
        )
        .unwrap();
    let keep = Keep {
        project_quota: a.len() as u64,
        ..Keep::standard()
    };
    let swept = outputs.sweep(&store, 10, &keep).unwrap();
    assert_eq!(swept.trimmed, 1);
    assert!(store.output(first.n).unwrap().unwrap().removed());
    assert!(!store.output(second.n).unwrap().unwrap().removed());
    let standard = Keep::standard();
    assert_eq!(standard.project_quota, 2 * 1024 * 1024 * 1024);
    assert_eq!(standard.total_quota, 10 * 1024 * 1024 * 1024);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn outputs_media_a_check_log_carries_its_check_id_and_is_masked_before_the_hash() {
    let (store, outputs, dir) = rig();
    let text = "step one\ntoken=abcdef123456 leaked\n";
    let saved = outputs
        .save(
            &store,
            &new("log", "text/plain", "r1", 1),
            &Extra {
                name: Some("full.log"),
                check_id: Some("w-1:abc:full:1"),
                ..Extra::default()
            },
            text.as_bytes(),
        )
        .unwrap();
    let row = store.output(saved.n).unwrap().unwrap();
    assert_eq!(row.check_id.as_deref(), Some("w-1:abc:full:1"));
    assert_eq!(saved.masked, 1);
    let kept = outputs.read(&saved.sha).unwrap();
    assert!(!String::from_utf8(kept).unwrap().contains("abcdef123456"));
    assert_ne!(saved.sha, super::outputs::sha_of(text.as_bytes()));
    let listed = store
        .outputs(&OutputQuery {
            limit: 10,
            ..OutputQuery::default()
        })
        .unwrap();
    assert_eq!(listed[0].check_id, row.check_id);
    let _ = std::fs::remove_dir_all(dir);
}
