use super::pages::{Labels, MakePage, PageRow, Pages};
use super::publish::{
    file_link, file_name, preview, publish, save_target, saved_target, stage, Connector,
    LocalFolder, PublishError, Target, LOCAL_FOLDER,
};
use super::store::MediaStore;
use super::tempfile;

fn made(dir: &std::path::Path) -> (Pages, PageRow) {
    let mut store = MediaStore::open(dir.join("media"), dir.join("rows.json"), u64::MAX);
    let mut pages = Pages::open(dir.join("pages"));
    let row = pages
        .make(
            &mut store,
            MakePage {
                title: "Morning Brief: Tuesday!",
                body: "# Today\n\n- Rain at noon & wind",
                media: &[],
                source_output: None,
                now: 5,
                marks: Vec::new(),
            },
            &Labels {
                ai_generated: "AI-generated".into(),
                made_by: "Made by Assistant".into(),
            },
        )
        .unwrap();
    (pages, row)
}

#[test]
fn a_local_folder_publish_copies_the_page_and_keeps_its_link() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    std::fs::create_dir_all(&out).unwrap();
    let (mut pages, row) = made(dir.path());
    let out = out.canonicalize().unwrap();
    let folder = LocalFolder::new(&out).unwrap();
    assert_eq!(folder.kind(), LOCAL_FOLDER);
    let done = publish(&mut pages, &row.id, &row.sha256, &folder).unwrap();
    let name = file_name(&row);
    assert!(name.starts_with("morning-brief-tuesday-"));
    let link = done.published.clone().unwrap();
    assert_eq!(link, file_link(&out.join(&name)));
    let copied = std::fs::read(out.join(&name)).unwrap();
    assert_eq!(
        copied,
        std::fs::read(pages.html_path(&row.id).unwrap()).unwrap()
    );
    let again = Pages::open(dir.path().join("pages"));
    assert_eq!(
        again.get(&row.id).unwrap().published.as_deref(),
        Some(link.as_str())
    );
}

#[test]
fn a_changed_page_or_a_bad_folder_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (mut pages, row) = made(dir.path());
    let folder = LocalFolder::new(dir.path()).unwrap();
    assert_eq!(
        publish(&mut pages, &row.id, "0000", &folder).unwrap_err(),
        PublishError::Changed
    );
    assert_eq!(
        LocalFolder::new(std::path::Path::new("relative")).err(),
        Some(PublishError::Folder)
    );
    assert_eq!(
        LocalFolder::new(&dir.path().join("missing")).err(),
        Some(PublishError::Folder)
    );
    assert_eq!(
        publish(&mut pages, "p404", &row.sha256, &folder)
            .unwrap_err()
            .code(),
        "page_not_found"
    );
}

#[cfg(unix)]
#[test]
fn a_linked_folder_is_kept_as_the_real_folder() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir_all(real.join("sub")).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let real = real.canonicalize().unwrap();
    let folder = LocalFolder::new(&link).unwrap();
    assert_eq!(folder.place(), real.display().to_string());
    let dotted = LocalFolder::new(&link.join("sub").join("..")).unwrap();
    assert_eq!(dotted.place(), real.display().to_string());
    let file = real.join("f.txt");
    std::fs::write(&file, b"x").unwrap();
    assert_eq!(LocalFolder::new(&file).err(), Some(PublishError::Folder));
}

#[test]
fn a_page_swapped_after_the_card_is_refused_and_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    std::fs::create_dir_all(&out).unwrap();
    let (mut pages, row) = made(dir.path());
    let staged = stage(&pages, &row.id).unwrap();
    assert_eq!(staged.sha256, row.sha256);
    assert!(staged.preview().contains("Rain at noon"));
    std::fs::write(pages.html_path(&row.id).unwrap(), b"<body>swapped</body>").unwrap();
    let folder = LocalFolder::new(&out).unwrap();
    assert_eq!(
        publish(&mut pages, &row.id, &staged.sha256, &folder).unwrap_err(),
        PublishError::Changed
    );
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0);
    assert_eq!(pages.get(&row.id).unwrap().published, None);
    assert_eq!(stage(&pages, &row.id).unwrap_err(), PublishError::Changed);
}

#[test]
fn publishing_again_replaces_the_earlier_copy() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    std::fs::create_dir_all(&out).unwrap();
    let (mut pages, row) = made(dir.path());
    let folder = LocalFolder::new(&out).unwrap();
    let name = file_name(&row);
    assert!(!folder.holds(&name));
    std::fs::write(out.join(&name), b"old").unwrap();
    assert!(folder.holds(&name));
    publish(&mut pages, &row.id, &row.sha256, &folder).unwrap();
    assert_eq!(
        std::fs::read(out.join(&name)).unwrap(),
        std::fs::read(pages.html_path(&row.id).unwrap()).unwrap()
    );
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 1);
}

#[test]
fn the_link_is_percent_encoded() {
    assert_eq!(
        file_link(std::path::Path::new("/tmp/My Pages/a#b?c%.html")),
        "file:///tmp/My%20Pages/a%23b%3Fc%25.html"
    );
}

#[test]
fn the_picked_folder_is_kept_once() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(saved_target(dir.path()), None);
    let target = Target {
        kind: LOCAL_FOLDER.into(),
        folder: "/tmp/x".into(),
    };
    save_target(dir.path(), &target).unwrap();
    assert_eq!(saved_target(dir.path()), Some(target));
}

#[test]
fn the_preview_is_the_page_text_without_style_or_tags() {
    let dir = tempfile::tempdir().unwrap();
    let (pages, row) = made(dir.path());
    let html = std::fs::read_to_string(pages.html_path(&row.id).unwrap()).unwrap();
    let shown = preview(&html);
    assert!(shown.contains("Rain at noon"), "{shown}");
    assert!(!shown.contains('<') && !shown.contains("prefers-color-scheme"));
}

#[test]
fn the_preview_skips_comments_hidden_tags_and_finds_any_body_case() {
    let html = "<html><head><title>T</title></head><!-- <body> --><BODY class=x>\
        <!-- a <script> in a comment -->Shown one\
        <noscript>no script</noscript><textarea>typed</textarea>\
        <template>tpl</template><style>p{}</style><script>evil()</script>\
        <scripts-are-ok>Shown two</scripts-are-ok></BODY></html>";
    let shown = preview(html);
    assert_eq!(shown, "Shown one Shown two");
    assert_eq!(preview("<p>Bare</p><!-- unclosed <script"), "Bare");
    assert_eq!(preview("no tags at all"), "no tags at all");
}

#[test]
fn the_preview_reads_quoted_attributes_and_browser_comment_ends() {
    assert_eq!(
        preview("<body><div title=\"> fake\" data-x='> also'>Real</div></body>"),
        "Real"
    );
    assert_eq!(preview("<body><p class=it's>Kept</p></body>"), "Kept");
    assert_eq!(preview("<body>A<!-->B<!--->C</body>"), "A B C");
    assert_eq!(preview("<body>A<!-- hidden --!>B</body>"), "A B");
}

#[test]
fn the_preview_reads_many_ampersands_without_a_semicolon() {
    let html = format!("<body>{}é&amp;x</body>", "& ".repeat(50_000));
    let begun = std::time::Instant::now();
    let shown = preview(&html);
    assert!(begun.elapsed() < std::time::Duration::from_secs(5));
    assert!(shown.starts_with("& &"));
    assert_eq!(preview("<body>a&ééééé;b&amp;c</body>"), "a&ééééé;b c");
}

#[test]
fn the_preview_reads_many_comments_in_one_pass() {
    let html = format!(
        "<body>A{}B<!-- x - -- y --!>C</body>",
        "<!---->".repeat(100_000)
    );
    let begun = std::time::Instant::now();
    let shown = preview(&html);
    assert!(begun.elapsed() < std::time::Duration::from_secs(5));
    assert_eq!(shown, "A B C");
}
