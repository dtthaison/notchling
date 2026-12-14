use super::pages::{Labels, MakePage, PageRow, Pages};
use super::publish::{
    file_name, preview, publish, save_target, saved_target, Connector, LocalFolder, PublishError,
    Target, LOCAL_FOLDER,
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
    let folder = LocalFolder::new(&out).unwrap();
    assert_eq!(folder.kind(), LOCAL_FOLDER);
    let done = publish(&mut pages, &row.id, &row.sha256, &folder).unwrap();
    let name = file_name(&row);
    assert!(name.starts_with("morning-brief-tuesday-"));
    let link = done.published.clone().unwrap();
    assert_eq!(link, format!("file://{}", out.join(&name).display()));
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
fn a_linked_folder_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir_all(&real).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert_eq!(LocalFolder::new(&link).err(), Some(PublishError::Folder));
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
