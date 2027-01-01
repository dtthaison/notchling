use super::pages::{escape, page_id_ok, Labels, MakePage, PageError, Pages, MAX_PAGES};
use super::sniff_tests::png;
use super::store::{MediaStore, Put};
use super::tempfile;
use super::thumbs::{CodePreviewer, Previewer};
use super::{Origin, Trust, DAY_MS, KEEP_DAYS};

fn labels() -> Labels {
    Labels {
        ai_generated: "AI-generated".into(),
        made_by: "Made by Assistant".into(),
    }
}

#[test]
fn a_local_page_is_self_contained_escaped_and_holds_its_media() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = MediaStore::open(
        dir.path().join("media"),
        dir.path().join("rows.json"),
        u64::MAX,
    );
    let bytes = png(300, 200);
    let mut put = Put::new(&bytes, Origin::Made, Trust::Bot, 0);
    put.ai_generated = true;
    put.caption = "A <b>square</b>";
    let item = store.put(put).unwrap().item;
    let preview = CodePreviewer.preview(item.kind, &item.mime, &bytes);
    store.set_preview(&item.id, &preview).unwrap();
    let mut pages = Pages::open(dir.path().join("pages"));
    let row = pages
        .make(
            &mut store,
            MakePage {
                title: "Brief <script>",
                body: "# Today\n\n- one\n- two\n\nA line with <img src=x onerror=alert(1)>",
                media: std::slice::from_ref(&item.id),
                source_output: Some("o-3"),
                now: 5,
                marks: Vec::new(),
            },
            &labels(),
        )
        .unwrap();
    let html = std::fs::read_to_string(pages.html_path(&row.id).unwrap()).unwrap();
    assert!(html.contains("prefers-color-scheme:dark"));
    assert!(html.contains("default-src 'none'"));
    assert!(!html.contains("<script"));
    assert!(!html.contains("<img src=x"));
    assert!(html.contains("&lt;script&gt;"));
    assert!(html.contains("data:image/webp;base64,"));
    assert!(html.contains("AI-generated"));
    assert!(html.contains("A &lt;b&gt;square&lt;/b&gt;"));
    assert!(html.contains("<li>one</li>"));
    assert!(!html.contains("http://") && !html.contains("https://"));
    assert_eq!(
        store.sweep(KEEP_DAYS * DAY_MS + 10).unwrap(),
        Vec::<String>::new()
    );
    let pages_again = Pages::open(dir.path().join("pages"));
    assert_eq!(pages_again.get(&row.id).unwrap().title, "Brief <script>");
    pages.remove(&mut store, &row.id).unwrap();
    assert_eq!(store.sweep(KEEP_DAYS * DAY_MS + 10).unwrap(), vec![item.id]);
    assert!(pages.html_path(&row.id).is_none());
}

#[test]
fn a_page_needs_a_title() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = MediaStore::open(dir.path().join("m"), dir.path().join("r.json"), u64::MAX);
    let mut pages = Pages::open(dir.path().join("pages"));
    let err = pages
        .make(
            &mut store,
            MakePage {
                title: " \n ",
                body: "x",
                media: &[],
                source_output: None,
                now: 1,
                marks: Vec::new(),
            },
            &labels(),
        )
        .unwrap_err();
    assert_eq!(err.code(), "page_empty_title");
}

#[test]
fn a_row_with_a_bad_page_id_is_dropped_on_open() {
    let dir = tempfile::tempdir().unwrap();
    let pages_dir = dir.path().join("pages");
    std::fs::create_dir_all(&pages_dir).unwrap();
    let rows = serde_json::json!([
        {"id": "../../escape", "title": "a", "sha256": "", "created": 1},
        {"id": "p/x", "title": "b", "sha256": "", "created": 1},
        {"id": "pabc12", "title": "c", "sha256": "", "created": 1}
    ]);
    std::fs::write(pages_dir.join("pages.json"), rows.to_string()).unwrap();
    let pages = Pages::open(pages_dir);
    let ids: Vec<&str> = pages.rows().iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, vec!["pabc12"]);
    assert!(page_id_ok("pabc12"));
    assert!(!page_id_ok("p.."));
    assert!(!page_id_ok("xabc"));
    assert!(!page_id_ok(&format!("p{}", "a".repeat(40))));
}

#[test]
fn a_bot_keeps_at_most_max_pages() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = MediaStore::open(dir.path().join("m"), dir.path().join("r.json"), u64::MAX);
    let mut pages = Pages::open(dir.path().join("pages"));
    let make = |pages: &mut Pages, store: &mut MediaStore, n: i64| {
        pages.make(
            store,
            MakePage {
                title: "t",
                body: "x",
                media: &[],
                source_output: None,
                now: n,
                marks: Vec::new(),
            },
            &labels(),
        )
    };
    for n in 0..MAX_PAGES as i64 {
        make(&mut pages, &mut store, n).unwrap();
    }
    let err = make(&mut pages, &mut store, 1_000).unwrap_err();
    assert_eq!(err, PageError::Full);
    assert_eq!(err.code(), "pages_full");
    assert_eq!(pages.rows().len(), MAX_PAGES);
}

#[test]
fn media_pages_hold_counts_against_a_share_of_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = MediaStore::open(dir.path().join("m"), dir.path().join("r.json"), 4_000);
    let a = store
        .put(Put::new(&vec![b'a'; 600], Origin::Owner, Trust::Owner, 0))
        .unwrap()
        .item;
    let b = store
        .put(Put::new(&vec![b'b'; 600], Origin::Owner, Trust::Owner, 0))
        .unwrap()
        .item;
    let mut pages = Pages::open(dir.path().join("pages"));
    fn page(media: &[String]) -> MakePage<'_> {
        MakePage {
            title: "t",
            body: "x",
            media,
            source_output: None,
            now: 1,
            marks: Vec::new(),
        }
    }
    let first = pages
        .make(&mut store, page(std::slice::from_ref(&a.id)), &labels())
        .unwrap();
    pages
        .make(&mut store, page(std::slice::from_ref(&a.id)), &labels())
        .unwrap();
    assert_eq!(pages.held_bytes(&store, &[]), 600);
    let err = pages
        .make(&mut store, page(std::slice::from_ref(&b.id)), &labels())
        .unwrap_err();
    assert_eq!(err.code(), "pages_hold_full");
    pages.remove(&mut store, &first.id).unwrap();
    assert_eq!(pages.held_bytes(&store, &[]), 600);
}

#[test]
fn the_same_page_made_again_after_a_removal_gets_its_own_id() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = MediaStore::open(dir.path().join("m"), dir.path().join("r.json"), u64::MAX);
    let mut pages = Pages::open(dir.path().join("pages"));
    let mut make = |pages: &mut Pages| {
        pages
            .make(
                &mut store,
                MakePage {
                    title: "same",
                    body: "same",
                    media: &[],
                    source_output: None,
                    now: 1,
                    marks: Vec::new(),
                },
                &labels(),
            )
            .unwrap()
    };
    let one = make(&mut pages);
    let two = make(&mut pages);
    assert_ne!(one.id, two.id);
    let mut store2 = MediaStore::open(dir.path().join("m"), dir.path().join("r.json"), u64::MAX);
    pages.remove(&mut store2, &one.id).unwrap();
    let three = make(&mut pages);
    assert_ne!(three.id, two.id);
    assert!(pages.html_path(&two.id).unwrap().exists());
    assert!(pages.html_path(&three.id).unwrap().exists());
}

#[test]
fn escape_covers_quotes() {
    assert_eq!(escape("a\"b'c&"), "a&quot;b&#39;c&amp;");
}
