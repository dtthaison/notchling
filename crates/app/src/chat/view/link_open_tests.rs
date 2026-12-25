use std::path::{Path, PathBuf};

use gpui::{Entity, TestAppContext, VisualTestContext};
use notchling_locale as t;

use crate::chat::data::DataRoot;
use crate::chat::loader::Loader;
use crate::chat::view::ChatView;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn folder(tag: &str) -> Folder {
    let dir = std::env::temp_dir().join(format!("nl-link-open-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("docs")).unwrap();
    std::fs::write(dir.join("docs/notes.md"), "## A heading of the file\n").unwrap();
    Folder(dir)
}

fn chat<'a>(
    cx: &'a mut TestAppContext,
    folder: &Folder,
) -> (Entity<ChatView>, &'a mut VisualTestContext) {
    let cwd = folder.0.to_string_lossy().into_owned();
    let (chat, view) = cx.add_window_view(|window, cx| {
        let root = DataRoot::fixture(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat"));
        let mut loader = Loader::new(root.clone());
        let loaded = loader.load(None, super::super::now_ms());
        let mut view = ChatView::new(root, window, cx);
        view.apply(None, loader, loaded, cx);
        notchling_kit::ui::set_parts(cx, true);
        view
    });
    view.run_until_parked();
    view.update(|_, cx| {
        chat.update(cx, |view, _| {
            let selected = view.selected.clone();
            let session = view
                .sessions
                .iter_mut()
                .find(|s| Some(&s.agent.id) == selected.as_ref())
                .unwrap();
            session.agent.cwd = cwd;
        })
    });
    (chat, view)
}

fn click(chat: &Entity<ChatView>, view: &mut VisualTestContext, url: &str) {
    view.update(|window, cx| {
        chat.update(cx, |view, cx| view.open_link(url.to_owned(), window, cx))
    });
    view.run_until_parked();
}

fn shown_and_said(
    chat: &Entity<ChatView>,
    view: &mut VisualTestContext,
) -> (Option<PathBuf>, Option<String>) {
    view.update(|_, cx| {
        let chat = chat.read(cx);
        let shown = chat
            .page
            .shown
            .as_ref()
            .and_then(|shown| shown.file.as_ref())
            .map(|file| file.path.clone());
        (shown, chat.tools.error.clone())
    })
}

#[gpui::test]
fn a_link_to_a_heading_opens_the_file(cx: &mut TestAppContext) {
    let folder = folder("heading");
    let (chat, view) = chat(cx, &folder);
    click(&chat, view, "docs/notes.md#a-heading-of-the-file");
    assert_eq!(
        shown_and_said(&chat, view),
        (Some(folder.0.join("docs/notes.md")), None)
    );
}

#[gpui::test]
fn a_link_to_a_missing_file_says_so(cx: &mut TestAppContext) {
    let folder = folder("missing");
    let (chat, view) = chat(cx, &folder);
    click(&chat, view, "docs/gone.md#a-heading-of-the-file");
    assert_eq!(
        shown_and_said(&chat, view),
        (None, Some(t::chat::link_file_missing("docs/gone.md")))
    );
}

#[gpui::test]
fn a_heading_alone_stays_nothing(cx: &mut TestAppContext) {
    let folder = folder("alone");
    let (chat, view) = chat(cx, &folder);
    click(&chat, view, "#a-heading-of-the-file");
    assert_eq!(shown_and_said(&chat, view), (None, None));
}
