use std::time::{Duration, Instant};

use super::screen::{TermCell, TerminalScreen};

const JUDGE_WITHIN: Duration = Duration::from_millis(200);

pub(super) const RULE: char = '\u{2500}';

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Frame {
    Own,
    Unjudged,
    Foreign,
}

#[derive(Clone, Debug)]
pub(super) struct Frames {
    frame: Frame,
    pub(super) kept: Vec<Vec<TermCell>>,
    pub(super) kept_cursor: Option<(usize, usize)>,
    pub(super) shown_cursor: Option<(usize, usize)>,
    unjudged_since: Option<Instant>,
}

impl TerminalScreen {
    pub fn hold_foreign_frames(&mut self) {
        self.frames = Some(Frames {
            frame: Frame::Own,
            kept: vec![vec![TermCell::default(); self.cols]; self.rows],
            kept_cursor: None,
            shown_cursor: None,
            unjudged_since: None,
        });
    }

    pub fn settle(&mut self, now: Instant) -> bool {
        let Some(frames) = self.frames.as_mut() else {
            return false;
        };
        if frames.frame != Frame::Unjudged {
            frames.unjudged_since = None;
            return false;
        }
        let since = *frames.unjudged_since.get_or_insert(now);
        if now.saturating_duration_since(since) < JUDGE_WITHIN {
            return false;
        }
        frames.frame = Frame::Own;
        frames.unjudged_since = None;
        true
    }

    pub(super) fn held(&self) -> Option<&Frames> {
        self.frames.as_ref().filter(|f| f.frame != Frame::Own)
    }

    pub(super) fn frame_starts(&mut self) {
        let cursor = (self.cursor_row, self.cursor_col);
        let Some(frames) = self.frames.as_mut() else {
            return;
        };
        if frames.frame == Frame::Own {
            frames.kept.clone_from(&self.cells);
            frames.kept_cursor = if self.cursor_visible {
                Some(cursor)
            } else {
                frames.shown_cursor
            };
        }
        frames.frame = if self.cursor_visible {
            Frame::Own
        } else {
            Frame::Unjudged
        };
    }

    pub(super) fn frame_shows_cursor(&mut self) {
        let cursor = (self.cursor_row, self.cursor_col);
        if let Some(frames) = self.frames.as_mut() {
            frames.shown_cursor = Some(cursor);
            if frames.frame == Frame::Unjudged {
                frames.frame = Frame::Own;
            }
        }
    }

    pub(super) fn frame_is_foreign(&mut self) {
        if let Some(frames) = self.frames.as_mut() {
            frames.frame = Frame::Foreign;
        }
    }

    pub(super) fn release_frame(&mut self) {
        if let Some(frames) = self.frames.as_mut() {
            frames.frame = Frame::Own;
        }
    }

    pub(super) fn note_column(&mut self, column: i64) {
        if usize::try_from(column).is_ok_and(|c| c > self.cols) {
            self.frame_is_foreign();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROWS: usize = 6;
    const COLS: usize = 20;

    fn frame(width: usize, body: &str) -> String {
        let rule = RULE.to_string().repeat(width);
        format!("\x1b[?25l\x1b[2J\x1b[H{body}\r\n{rule}\r\n> \x1b[3;3H\x1b[?25h")
    }

    fn first() -> String {
        format!("\x1b[?1049h{}", frame(COLS, "first"))
    }

    fn wider() -> String {
        let full = frame(50, "wide\x1b[41Gfar");
        format!("{full}\x1b[?25l\x1b[H\x1b[4Bmore\x1b[?25h")
    }

    fn second() -> String {
        frame(COLS, "second")
    }

    fn attached() -> TerminalScreen {
        let mut screen = TerminalScreen::new(ROWS, COLS);
        screen.hold_foreign_frames();
        screen
    }

    fn after(stream: &str) -> Vec<String> {
        let mut screen = attached();
        screen.feed(stream.as_bytes());
        screen.lines()
    }

    #[test]
    fn a_wider_frame_leaves_the_last_own_one_on_show() {
        let mut screen = attached();
        screen.feed(first().as_bytes());
        let (lines, cells, shades) = (screen.lines(), screen.cells().to_vec(), screen.shades());
        screen.feed(wider().as_bytes());
        assert_eq!(screen.lines(), lines);
        assert_eq!(screen.cells(), cells);
        assert_eq!(screen.shades(), shades);
        assert_eq!(screen.cursor(), (2, 2));
        assert!(screen.cursor_visible());
        screen.feed(second().as_bytes());
        assert_eq!(screen.lines(), after(&second()));
    }

    #[test]
    fn no_split_of_the_bytes_shows_a_frame_that_is_not_ours() {
        let stream = [first(), wider(), second()].concat().into_bytes();
        let empty = vec![String::new(); ROWS];
        let (one, two) = (after(&first()), after(&second()));
        for at in 0..=stream.len() {
            let mut screen = attached();
            screen.feed(&stream[..at]);
            let shown = screen.lines();
            assert!(
                shown == empty || shown == one || shown == two,
                "split at {at}: {shown:?}"
            );
            screen.feed(&stream[at..]);
            assert_eq!(screen.lines(), two, "split at {at}");
        }
    }

    #[test]
    fn a_rule_that_wraps_is_enough_to_call_a_frame_foreign() {
        let mut screen = attached();
        screen.feed(first().as_bytes());
        screen.feed(frame(COLS + 1, "wide").as_bytes());
        assert_eq!(screen.lines(), after(&first()));
    }

    #[test]
    fn a_foreign_frame_drawn_with_the_cursor_on_show_is_held_too() {
        let mut screen = attached();
        screen.feed(first().as_bytes());
        screen.feed(b"\x1b[2J\x1b[H\x1b[30Gfar");
        assert_eq!(screen.lines(), after(&first()));
        screen.feed(b"\x1b[2J\x1b[Hnotice");
        assert_eq!(screen.lines()[0], "notice");
    }

    #[test]
    fn a_menu_that_never_shows_the_cursor_appears_once_it_settles() {
        let mut screen = attached();
        screen.feed(first().as_bytes());
        screen.feed(b"\x1b[?25l\x1b[2J\x1b[Hpick one");
        let start = Instant::now();
        assert!(!screen.settle(start));
        assert_eq!(screen.lines(), after(&first()));
        screen.feed(b"\r\nmore");
        assert!(screen.settle(start + JUDGE_WITHIN));
        assert_eq!(screen.lines()[..2], ["pick one", "more"]);
        assert!(!screen.settle(start + JUDGE_WITHIN * 2));
    }

    #[test]
    fn a_foreign_frame_never_settles() {
        let mut screen = attached();
        screen.feed(first().as_bytes());
        screen.feed(b"\x1b[?25l\x1b[2J\x1b[H\x1b[30Gfar");
        let start = Instant::now();
        assert!(!screen.settle(start));
        assert!(!screen.settle(start + JUDGE_WITHIN * 9));
        assert_eq!(screen.lines(), after(&first()));
    }

    #[test]
    fn with_no_own_frame_yet_the_screen_is_empty() {
        let mut screen = attached();
        screen.feed(wider().as_bytes());
        assert_eq!(screen.lines(), vec![String::new(); ROWS]);
        assert!(!screen.cursor_visible());
    }

    #[test]
    fn a_resize_while_held_keeps_the_grid_whole() {
        for (rows, cols) in [(2, 8), (9, 44)] {
            let mut screen = attached();
            screen.feed(first().as_bytes());
            screen.feed(wider().as_bytes());
            screen.resize(rows, cols);
            assert_eq!(screen.cells().len(), rows);
            assert!(screen.cells().iter().all(|row| row.len() == cols));
            let (row, col) = screen.cursor();
            assert!(row < rows && col < cols);
            assert!(screen.lines()[0].starts_with("first"));
            screen.feed(b"\x1b[?25l\x1b[2J\x1b[Hours\x1b[?25h");
            assert_eq!(screen.lines()[0], "ours");
            assert!(screen.lines()[1..].iter().all(String::is_empty));
        }
    }

    #[test]
    fn leaving_the_full_screen_shows_what_follows() {
        let mut screen = attached();
        screen.feed(first().as_bytes());
        screen.feed(wider().as_bytes());
        screen.feed(b"\x1b[?1049lgone");
        assert!(screen.lines().iter().any(|line| line.contains("gone")));
    }

    #[test]
    fn a_screen_that_was_not_asked_to_shows_every_frame() {
        let mut screen = TerminalScreen::new(ROWS, COLS);
        screen.feed(first().as_bytes());
        screen.feed(b"\x1b[?25l\x1b[2J\x1b[H\x1b[30Gfar\x1b[?25h");
        assert_eq!(screen.lines()[0].trim_start(), "f");
    }
}
