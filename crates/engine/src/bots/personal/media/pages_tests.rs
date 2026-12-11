use super::pages::{escape, Labels, MakePage, Pages};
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
            },
            &labels(),
        )
        .unwrap_err();
    assert_eq!(err.code(), "page_empty_title");
}

#[test]
fn escape_covers_quotes() {
    assert_eq!(escape("a\"b'c&"), "a&quot;b&#39;c&amp;");
}
