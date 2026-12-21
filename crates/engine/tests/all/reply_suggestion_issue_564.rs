use notchling_engine::reply::exec::{
    execute_clearing, execute_suggesting, Clearing, Failure, Markers, NoQueueLog, Outcome, Pty,
};
use notchling_engine::reply::keys::{ENTER, PASTE_END, PASTE_START};
use notchling_engine::reply::plan;
use notchling_engine::terminal::input_box::{self, holds_message};
use notchling_engine::terminal::{Shade, TerminalScreen};
use std::time::Duration;

const FIXTURE: &str = include_str!("../fixtures/notchling/terminal/suggestion-box-564.txt");
const SUGGESTION: &str = "[Image] review the next page";
const DIM: &str = "\x1b[2m";
const NORMAL: &str = "\x1b[22m";
const BOX_ROW: usize = 2;

struct Terminal {
    screen: TerminalScreen,
    clock: u64,
    sent: Vec<String>,
}

fn rows(dim: bool, text: &str) -> Vec<String> {
    FIXTURE
        .lines()
        .enumerate()
        .map(|(n, row)| match (n == BOX_ROW, dim) {
            (true, true) => format!("❯\u{a0}{DIM}{text}{NORMAL}"),
            (true, false) => format!("❯\u{a0}{text}"),
            (false, _) => row.to_string(),
        })
        .collect()
}

fn feed(screen: &mut TerminalScreen, rows: &[String], cursor: (usize, usize)) {
    let mut frame = String::from("\x1b[2J\x1b[H");
    for (n, row) in rows.iter().enumerate() {
        frame.push_str(&format!("\x1b[{};1H{row}", n + 1));
    }
    frame.push_str(&format!("\x1b[{};{}H\x1b[?25h", cursor.0 + 1, cursor.1 + 1));
    screen.feed(frame.as_bytes());
}

impl Terminal {
    fn showing(dim: bool) -> Terminal {
        let mut screen = TerminalScreen::new(16, 80);
        feed(&mut screen, &rows(dim, SUGGESTION), (BOX_ROW, 2));
        Terminal {
            screen,
            clock: 0,
            sent: Vec::new(),
        }
    }

    fn draw(&mut self, text: &str) {
        let at = 2 + text.chars().count();
        feed(&mut self.screen, &rows(false, text), (BOX_ROW, at));
    }
}

impl Pty for Terminal {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        let typed = String::from_utf8_lossy(bytes).into_owned();
        if let Some(text) = typed
            .strip_prefix(PASTE_START)
            .and_then(|t| t.strip_suffix(PASTE_END))
        {
            self.draw(text);
        } else if typed == ENTER {
            let row = self.screen.lines()[BOX_ROW].clone();
            self.sent
                .push(row.trim_start_matches('❯').trim().to_string());
            self.draw("");
        }
        Ok(())
    }

    fn wait_quiet(&mut self, quiet: Duration, _timeout: Duration) -> bool {
        self.clock += quiet.as_millis() as u64;
        true
    }

    fn screen(&mut self) -> Vec<String> {
        self.screen.lines()
    }

    fn cursor(&mut self) -> Option<(usize, usize)> {
        self.screen.cursor_visible().then(|| self.screen.cursor())
    }

    fn shades(&mut self) -> Vec<Vec<Shade>> {
        self.screen.shades()
    }

    fn sleep(&mut self, duration: Duration) {
        self.clock += duration.as_millis() as u64;
    }

    fn now_ms(&self) -> u64 {
        self.clock
    }
}

fn clearing(any: bool) -> Clearing {
    Clearing {
        earlier: Vec::new(),
        any,
    }
}

fn read(pty: &mut Terminal, suggestion: Option<&str>) -> input_box::Input {
    let (lines, cursor, shades) = (pty.screen(), pty.cursor(), pty.shades());
    input_box::read_suggested(&lines, cursor, &shades, suggestion).expect("a box")
}

fn dim_at(pty: &mut Terminal, text: &str, cursor: (usize, usize)) {
    let row = rows(true, text);
    feed(&mut pty.screen, &row, cursor);
}

#[test]
fn a_dim_suggestion_is_not_text_in_the_box_wherever_the_cursor_is() {
    for cursor in [(BOX_ROW, 2), (BOX_ROW, 2 + SUGGESTION.chars().count())] {
        let mut pty = Terminal::showing(true);
        dim_at(&mut pty, SUGGESTION, cursor);
        let (lines, at, shades) = (pty.screen(), pty.cursor(), pty.shades());
        let plain = input_box::read_shaded(&lines, at, &shades).expect("a box");
        assert!(
            !plain.empty,
            "without the suggestion it is text: {cursor:?}"
        );
        assert!(read(&mut pty, Some(SUGGESTION)).empty, "{cursor:?}");
    }
}

#[test]
fn text_that_is_not_dim_stays_held_even_when_it_equals_the_suggestion() {
    let mut pty = Terminal::showing(false);
    assert_eq!(pty.cursor(), Some((BOX_ROW, 2)));
    assert!(!read(&mut pty, Some(SUGGESTION)).empty);
}

#[test]
fn a_suggestion_without_letters_never_matches() {
    for letterless in ["?", "...", "👍"] {
        let mut plain = Terminal::showing(false);
        feed(&mut plain.screen, &rows(false, letterless), (BOX_ROW, 2));
        assert!(!read(&mut plain, Some(letterless)).empty, "{letterless}");
    }
}

#[test]
fn a_dim_suggestion_that_does_not_match_the_session_is_still_held_when_it_has_a_chip() {
    let mut pty = Terminal::showing(true);
    assert!(!read(&mut pty, Some("something else")).empty);
}

#[test]
fn typed_text_with_the_cursor_after_it_is_still_held() {
    let mut pty = Terminal::showing(false);
    pty.draw(SUGGESTION);
    let input = read(&mut pty, Some(SUGGESTION));
    assert!(!input.empty);
    assert!(holds_message(&input.typed(), SUGGESTION));
}

#[test]
fn other_text_with_the_cursor_before_it_is_held() {
    let mut pty = Terminal::showing(false);
    let other = rows(false, "a note the user wrote");
    feed(&mut pty.screen, &other, (BOX_ROW, 2));
    assert!(!read(&mut pty, Some(SUGGESTION)).empty);
}

#[test]
fn clear_box_and_send_types_over_a_suggestion() {
    for (dim, any) in [(true, true), (true, false)] {
        let mut pty = Terminal::showing(dim);
        let played = execute_suggesting(
            &plan::reply_in("hello there"),
            &mut pty,
            &Markers,
            &mut NoQueueLog,
            &mut Vec::new(),
            &clearing(any),
            Some(SUGGESTION),
        );
        assert_eq!(played, Ok(Outcome { taken: false }), "dim {dim}, any {any}");
        assert_eq!(pty.sent, vec!["hello there".to_string()]);
    }
}

#[test]
fn without_the_suggestion_known_the_same_box_is_still_held() {
    let mut pty = Terminal::showing(false);
    let played = execute_clearing(
        &plan::reply_in("hello there"),
        &mut pty,
        &Markers,
        &mut NoQueueLog,
        &mut Vec::new(),
        &clearing(false),
    );
    assert_eq!(played, Err(Failure::NotCleared));
    assert!(pty.sent.is_empty());
}
