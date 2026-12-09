use gpui::{ClipboardItem, Context};
use objc2::rc::Retained;
use objc2::{msg_send, ClassType, MainThreadMarker};
use objc2_app_kit::NSPasteboard;
use objc2_foundation::{NSArray, NSString};

use notchling_engine::markdown::html::to_html;

const PLAIN: &str = "public.utf8-plain-text";
const HTML: &str = "public.html";
const CHARSET: &str = "<meta charset=\"utf-8\">";

trait Board {
    fn declare(&self, kinds: &[&str]);
    fn put(&self, kind: &str, text: &str) -> bool;
    fn clear(&self);
}

struct General(Retained<NSPasteboard>);

impl General {
    fn open(_main: MainThreadMarker) -> Option<General> {
        let board: Option<Retained<NSPasteboard>> =
            unsafe { msg_send![NSPasteboard::class(), generalPasteboard] };
        board.map(General)
    }
}

impl Board for General {
    fn declare(&self, kinds: &[&str]) {
        let kinds: Vec<Retained<NSString>> = kinds.iter().map(|k| NSString::from_str(k)).collect();
        unsafe {
            self.0
                .declareTypes_owner(&NSArray::from_retained_slice(&kinds), None);
        }
    }

    fn put(&self, kind: &str, text: &str) -> bool {
        self.0
            .setString_forType(&NSString::from_str(text), &NSString::from_str(kind))
    }

    fn clear(&self) {
        self.0.clearContents();
    }
}

fn write_both(board: &impl Board, plain: &str, html: &str) -> bool {
    board.declare(&[PLAIN, HTML]);
    let page = format!("{CHARSET}{html}");
    if board.put(PLAIN, plain) && board.put(HTML, &page) {
        return true;
    }
    board.clear();
    false
}

pub fn copy_rich<V: 'static>(markdown: &str, cx: &mut Context<V>) {
    copy_with_html(markdown, &to_html(markdown), cx);
}

pub fn copy_with_html<V: 'static>(plain: &str, html: &str, cx: &mut Context<V>) {
    let wrote = !html.is_empty()
        && MainThreadMarker::new()
            .and_then(General::open)
            .is_some_and(|board| write_both(&board, plain, html));
    if !wrote {
        cx.write_to_clipboard(ClipboardItem::new_string(plain.to_owned()));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    struct Fake {
        log: RefCell<Vec<String>>,
        fail: Option<&'static str>,
    }

    impl Board for Fake {
        fn declare(&self, kinds: &[&str]) {
            self.log.borrow_mut().push(format!("declare {kinds:?}"));
        }

        fn put(&self, kind: &str, text: &str) -> bool {
            self.log.borrow_mut().push(format!("put {kind} {text}"));
            self.fail != Some(kind)
        }

        fn clear(&self) {
            self.log.borrow_mut().push("clear".to_owned());
        }
    }

    #[test]
    fn writes_the_markdown_as_text_and_the_page_as_html() {
        let board = Fake {
            log: RefCell::default(),
            fail: None,
        };
        assert!(write_both(&board, "**a**", "<strong>a</strong>"));
        let log = board.log.borrow();
        assert_eq!(
            log[0],
            "declare [\"public.utf8-plain-text\", \"public.html\"]"
        );
        assert_eq!(log[1], "put public.utf8-plain-text **a**");
        assert_eq!(
            log[2],
            "put public.html <meta charset=\"utf-8\"><strong>a</strong>"
        );
    }

    #[test]
    fn a_failed_write_clears_the_half_written_board() {
        let board = Fake {
            log: RefCell::default(),
            fail: Some(HTML),
        };
        assert!(!write_both(&board, "a", "<p>a</p>"));
        assert_eq!(board.log.borrow().last().map(String::as_str), Some("clear"));
    }
}
