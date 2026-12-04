pub const COMMAND_LINES: usize = 40;
pub const COMMAND_BYTES: usize = 4096;

pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' => out.push('\n'),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\x{:02x}", c as u32)),
            '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {
                out.push_str(&format!("\\u{{{:x}}}", c as u32))
            }
            c => out.push(c),
        }
    }
    out
}

pub fn command(text: &str) -> String {
    let mut shown = String::new();
    let mut lines = text.lines();
    let mut taken = 0;
    let mut more = 0;
    while let Some(line) = lines.next() {
        if taken >= COMMAND_LINES || shown.len() >= COMMAND_BYTES {
            more = 1 + lines.count();
            break;
        }
        if taken > 0 {
            shown.push('\n');
        }
        let room = COMMAND_BYTES.saturating_sub(shown.len());
        if line.len() > room {
            let mut end = room;
            while !line.is_char_boundary(end) {
                end -= 1;
            }
            shown.push_str(&line[..end]);
            shown.push_str(" ...");
            more = lines.count();
            break;
        }
        shown.push_str(line);
        taken += 1;
    }
    if more > 0 {
        shown.push_str(&format!("\n({more} more lines)"));
    }
    plain(&shown)
}

pub fn size(text: &str) -> String {
    let lines = text.lines().count();
    format!(
        "{} bytes, {} line{}",
        text.len(),
        lines,
        if lines == 1 { "" } else { "s" }
    )
}
