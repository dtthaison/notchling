use std::path::{Path, PathBuf};

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::{Leave, Opens};
use crate::chat::data::DataRoot;
use crate::chat::loader::Loader;
use crate::chat::view::ChatView;

struct Files {
    dir: PathBuf,
    a: PathBuf,
    b: PathBuf,
    data: PathBuf,
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn files(tag: &str) -> Files {
    let dir = std::env::temp_dir().join(format!("nl-edit-flow-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("work")).unwrap();
    let a = dir.join("work/a.txt");
    let b = dir.join("work/b.txt");
    std::fs::write(&a, "one\n").unwrap();
    std::fs::write(&b, "other\n").unwrap();
    Files {
        data: dir.join("data"),
        dir,
        a,
        b,
    }
}

fn chat(cx: &mut TestAppContext) -> (Entity<ChatView>, &mut VisualTestContext) {
    cx.add_window_view(|window, cx| {
        let root = DataRoot::fixture(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat"));
        let mut loader = Loader::new(root.clone());
        let loaded = loader.load(None, super::super::now_ms());
        let mut view = ChatView::new(root, window, cx);
        view.apply(None, loader, loaded, cx);
        notchling_kit::ui::set_parts(cx, true);
        view
    })
}

fn leaving(view: &ChatView) -> Option<Leave> {
    view.page
        .edit
        .as_ref()
        .and_then(|edit| edit.leaving.clone())
}

fn type_text(view: &mut ChatView, text: &str, cx: &mut gpui::Context<ChatView>) {
    let editor = view.page.edit.as_ref().unwrap().editor.clone();
    editor.update(cx, |editor, cx| editor.set_text(text, cx));
}

fn shown_path(view: &ChatView) -> Option<PathBuf> {
    view.page
        .shown
        .as_ref()
        .and_then(|shown| shown.file.as_ref())
        .map(|file| file.path.clone())
}

#[gpui::test]
fn closing_the_panel_or_changing_conversation_sweeps_pictures(cx: &mut TestAppContext) {
    use crate::mac::images::tests::{held, hold, install_hidden};

    let _installed = cx.update(install_hidden);
    let (chat, view) = chat(cx);
    view.run_until_parked();
    let settle = |view: &mut VisualTestContext| {
        view.run_until_parked();
        view.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        view.run_until_parked();
    };
    settle(view);

    view.update(|_, cx| hold(cx, 1));
    settle(view);
    assert_eq!(view.update(|_, cx| held(cx)), 1, "nothing closed");

    view.update(|_, cx| chat.update(cx, |v, cx| v.close_page(cx)));
    settle(view);
    assert_eq!(view.update(|_, cx| held(cx)), 0);

    let f = files("replaces-a-picture");
    view.update(|_, cx| hold(cx, 3));
    view.update(|window, cx| {
        chat.update(cx, |v, cx| {
            v.show_page(Opens::File(f.a.clone()), "", window, cx);
        })
    });
    settle(view);
    assert_eq!(view.update(|_, cx| held(cx)), 0, "another file took over");

    view.update(|_, cx| hold(cx, 2));
    view.update(|_, cx| {
        chat.update(cx, |v, cx| {
            v.selected = Some("another".into());
            cx.notify();
        })
    });
    settle(view);
    assert_eq!(view.update(|_, cx| held(cx)), 0);
}

#[gpui::test]
fn unsaved_text_stops_switching_closing_and_done_until_the_user_chooses(cx: &mut TestAppContext) {
    let f = files("leave");
    let (chat, view) = chat(cx);
    view.update(|window, cx| {
        chat.update(cx, |v, cx| {
            v.page.draft_dir = Some(f.data.clone());
            v.show_page(Opens::File(f.a.clone()), "", window, cx);
            v.file_start_edit(window, cx);
            type_text(v, "changed\n", cx);

            v.show_page(Opens::File(f.b.clone()), "", window, cx);
            assert_eq!(
                leaving(v),
                Some(Leave::Show(Opens::File(f.b.clone()), String::new()))
            );
            assert_eq!(shown_path(v), Some(f.a.clone()));
            v.file_leave_keep(window, cx);
            assert_eq!(leaving(v), None);
            assert!(v.page.edit.as_ref().unwrap().unsaved(cx));

            v.close_page(cx);
            assert_eq!(leaving(v), Some(Leave::Close));
            assert!(v.page.shown.is_some());
            v.file_leave_keep(window, cx);

            v.file_done(cx);
            assert_eq!(leaving(v), Some(Leave::Done));
            v.file_leave_discard(window, cx);
            assert!(v.page.edit.is_none());
            assert_eq!(std::fs::read_to_string(&f.a).unwrap(), "one\n");

            v.file_start_edit(window, cx);
            type_text(v, "saved\n", cx);
            v.show_page(Opens::File(f.b.clone()), "", window, cx);
            assert!(leaving(v).is_some());
            v.file_leave_save(window, cx);
            assert!(v.page.edit.is_none());
            assert_eq!(shown_path(v), Some(f.b.clone()));
            assert_eq!(std::fs::read_to_string(&f.a).unwrap(), "saved\n");
        })
    });
}

#[gpui::test]
fn a_closed_window_keeps_unsaved_text_as_a_draft_offered_on_reopen(cx: &mut TestAppContext) {
    let f = files("draft");
    let (chat, view) = chat(cx);
    view.update(|window, cx| {
        chat.update(cx, |v, cx| {
            v.page.draft_dir = Some(f.data.clone());
            v.show_page(Opens::File(f.a.clone()), "", window, cx);
            v.file_start_edit(window, cx);
            type_text(v, "kept\n", cx);
            v.file_window_closed(cx);
            assert!(v.page.edit.is_none());
            assert_eq!(std::fs::read_to_string(&f.a).unwrap(), "one\n");
            assert_eq!(std::fs::read_dir(f.dir.join("work")).unwrap().count(), 2);

            v.file_start_edit(window, cx);
            let edit = v.page.edit.as_ref().unwrap();
            assert_eq!(edit.draft.as_deref(), Some("kept\n"));
            assert_eq!(edit.editor.read(cx).text(), "one\n");
            v.file_restore_draft(window, cx);
            let edit = v.page.edit.as_ref().unwrap();
            assert_eq!(edit.draft, None);
            assert_eq!(edit.editor.read(cx).text(), "kept\n");
            assert!(edit.unsaved(cx));
            assert_eq!(notchling_engine::file_edit::load_draft(&f.data, &f.a), None);
        })
    });
}
