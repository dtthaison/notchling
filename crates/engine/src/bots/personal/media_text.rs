pub fn to_base64(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(text).ok()
}

pub const MARK: &str = "[notchling-media ";

pub fn marker(bot: &str, id: &str) -> String {
    format!("{MARK}{bot}/{id}]")
}

pub fn markers(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(MARK) {
        rest = &rest[at + MARK.len()..];
        let Some(end) = rest.find(']') else { break };
        let named = &rest[..end];
        rest = &rest[end + 1..];
        let Some((bot, id)) = named.split_once('/') else {
            continue;
        };
        let fine = |s: &str| {
            !s.is_empty()
                && s.len() <= 64
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        };
        if fine(bot) && fine(id) && !out.iter().any(|(b, i)| b == bot && i == id) {
            out.push((bot.to_string(), id.to_string()));
        }
    }
    out
}

pub fn without_markers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(MARK) {
        out.push_str(&rest[..at]);
        let after = &rest[at + MARK.len()..];
        match after.find(']') {
            Some(end) => rest = &after[end + 1..],
            None => {
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out.trim_end().to_string()
}

pub fn with_markers(text: &str, bot: &str, media: &[String]) -> String {
    let base = without_markers(text);
    if media.is_empty() {
        return base;
    }
    let marks: Vec<String> = media.iter().map(|m| marker(bot, m)).collect();
    format!("{base}\n\n{}", marks.join(" "))
}
