use std::borrow::Cow;
use url::Url;

pub(super) fn convert(mut source: &str, base: &Url, limit: usize) -> String {
    let mut page = Page::default();
    let mut hidden = Vec::new();
    while !source.is_empty() && page.text.len() <= limit {
        if let Some(comment) = source.strip_prefix("<!--") {
            source = comment.split_once("-->").map_or("", |(_, rest)| rest);
        } else if let Some((tag, rest)) = Tag::parse(source) {
            source = rest;
            match (tag.name.as_str(), tag.closing) {
                ("script" | "style", false) => source = skip_raw(source, &tag.name),
                ("head" | "nav" | "template", false) => hidden.push(tag.name),
                (_, true) if hidden.last() == Some(&tag.name) => {
                    hidden.pop();
                }
                _ if hidden.is_empty() => page.tag(tag, base),
                _ => {}
            }
        } else {
            let start = usize::from(source.starts_with('<'));
            let end = source[start..]
                .find('<')
                .map_or(source.len(), |i| start + i);
            if hidden.is_empty() {
                page.write(&entities(&source[..end]));
            }
            source = &source[end..];
        }
    }
    if page.text.len() > limit {
        page.text.truncate(page.text.floor_char_boundary(limit));
        page.text.push_str("\n\n[WebFetch text truncated.]");
    }
    page.text.trim().to_owned()
}

#[derive(Default)]
struct Page {
    text: String,
    space: bool,
    pre: bool,
    link: Option<(usize, Url)>,
    lists: Vec<Option<usize>>,
}

impl Page {
    fn write(&mut self, text: &str) {
        if self.pre {
            self.text.push_str(text);
            return;
        }
        for c in text.chars() {
            if c.is_whitespace() {
                self.space = true;
            } else {
                self.flush_space();
                self.text.push(c);
            }
        }
    }

    fn flush_space(&mut self) {
        if self.space && !self.text.is_empty() && !self.text.ends_with(['\n', ' ']) {
            self.text.push(' ');
        }
        self.space = false;
    }

    fn line_break(&mut self, lines: usize) {
        self.space = false;
        if !self.text.is_empty() {
            let existing = self
                .text
                .bytes()
                .rev()
                .take_while(|b| *b == b'\n')
                .take(lines)
                .count();
            self.text
                .extend(std::iter::repeat_n('\n', lines - existing));
        }
    }

    fn tag(&mut self, tag: Tag<'_>, base: &Url) {
        let name = tag.name.as_str();
        match (name, tag.closing) {
            ("pre", false) => {
                self.line_break(2);
                self.text.push_str("```\n");
                self.pre = true;
            }
            ("pre", true) if self.pre => {
                self.line_break(1);
                self.text.push_str("```");
                self.pre = false;
                self.line_break(2);
            }
            ("br", false) => self.line_break(1),
            _ if self.pre => {}
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", closing) => {
                self.line_break(2);
                if !closing {
                    self.text.extend(std::iter::repeat_n(
                        '#',
                        usize::from(name.as_bytes()[1] - b'0'),
                    ));
                    self.text.push(' ');
                }
            }
            ("p" | "article" | "section" | "div" | "blockquote", _) => self.line_break(2),
            ("ul" | "ol", false) => {
                self.line_break(1);
                self.lists.push((name == "ol").then_some(1));
            }
            ("ul" | "ol", true) => {
                self.lists.pop();
                self.line_break(1);
            }
            ("li", false) => {
                self.line_break(1);
                self.text.extend(std::iter::repeat_n(
                    ' ',
                    self.lists.len().saturating_sub(1).min(16) * 2,
                ));
                if let Some(Some(number)) = self.lists.last_mut() {
                    self.text.push_str(&format!("{number}. "));
                    *number += 1;
                } else {
                    self.text.push_str("- ");
                }
            }
            ("li", true) => self.line_break(1),
            ("a", false) => {
                self.end_link();
                if let Some(url) = tag.attribute("href").and_then(|href| link_url(base, href)) {
                    self.flush_space();
                    self.link = Some((self.text.len(), url));
                    self.text.push('[');
                }
            }
            ("a", true) => self.end_link(),
            ("code", closing) => {
                if !closing {
                    self.flush_space();
                }
                self.text.push('`');
            }
            _ => {}
        }
    }

    fn end_link(&mut self) {
        if let Some((start, url)) = self.link.take() {
            if self.text.len() == start + 1 {
                self.text.pop();
                return;
            }
            self.text.push_str("](");
            self.text
                .push_str(&url.as_str().replace('(', "%28").replace(')', "%29"));
            self.text.push(')');
        }
    }
}

struct Tag<'a> {
    name: String,
    closing: bool,
    attributes: &'a str,
}

impl<'a> Tag<'a> {
    fn parse(source: &'a str) -> Option<(Self, &'a str)> {
        let body = source.strip_prefix('<')?;
        let closing = body.starts_with('/');
        let body = if closing { &body[1..] } else { body };
        if !body
            .as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'!')
        {
            return None;
        }
        let mut quote = None;
        let end = body.bytes().position(|b| {
            match (quote, b) {
                (None, b'>' | b'<') => return true,
                (None, b'\'' | b'"') => quote = Some(b),
                (Some(q), b) if q == b => quote = None,
                _ => {}
            }
            false
        })?;
        if body.as_bytes()[end] != b'>' {
            return None;
        }
        let content = &body[..end];
        let name_end = content
            .find(|c: char| c.is_ascii_whitespace() || c == '/')
            .unwrap_or(content.len());
        Some((
            Self {
                name: content[..name_end].to_ascii_lowercase(),
                closing,
                attributes: &content[name_end..],
            },
            &body[end + 1..],
        ))
    }

    fn attribute(&self, wanted: &str) -> Option<&'a str> {
        let mut rest = self.attributes;
        while !rest.is_empty() {
            rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
            let end = rest
                .find(|c: char| c.is_ascii_whitespace() || c == '=')
                .unwrap_or(rest.len());
            let name = &rest[..end];
            rest = rest[end..].trim_start();
            let Some(value) = rest.strip_prefix('=') else {
                continue;
            };
            let value = value.trim_start();
            let (value, after) = if let Some(q @ ('\'' | '"')) = value.chars().next() {
                value[1..].split_once(q)?
            } else {
                let end = value.find(char::is_whitespace).unwrap_or(value.len());
                value.split_at(end)
            };
            if name.eq_ignore_ascii_case(wanted) {
                return Some(value);
            }
            rest = after;
        }
        None
    }
}

fn skip_raw<'a>(source: &'a str, name: &str) -> &'a str {
    for (at, _) in source.match_indices("</") {
        let body = &source[at + 2..];
        if body
            .get(..name.len())
            .is_some_and(|candidate| candidate.eq_ignore_ascii_case(name))
            && body
                .as_bytes()
                .get(name.len())
                .is_some_and(|b| b.is_ascii_whitespace() || matches!(b, b'>' | b'/'))
        {
            return body.split_once('>').map_or("", |(_, rest)| rest);
        }
    }
    ""
}

fn link_url(base: &Url, href: &str) -> Option<Url> {
    if href.len() > 2048 {
        return None;
    }
    let url = base.join(&entities(href)).ok()?;
    (url.as_str().len() <= 2048
        && matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(url)
}

fn entities(mut text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let mut decoded = String::with_capacity(text.len());
    while let Some((plain, rest)) = text.split_once('&') {
        decoded.push_str(plain);
        let end = rest.as_bytes().iter().take(16).position(|b| *b == b';');
        if let Some((end, c)) = end.and_then(|i| entity(&rest[..i]).map(|c| (i, c))) {
            decoded.push(c);
            text = &rest[end + 1..];
            continue;
        }
        decoded.push('&');
        text = rest;
    }
    decoded.push_str(text);
    Cow::Owned(decoded)
}

fn entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "copy" => '©',
        "ndash" => '–',
        "mdash" => '—',
        _ => {
            let number = name.strip_prefix('#')?;
            let value = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            let c = char::from_u32(value)?;
            if c.is_control() && !matches!(c, '\r' | '\n' | '\t') {
                return None;
            }
            c
        }
    })
}
