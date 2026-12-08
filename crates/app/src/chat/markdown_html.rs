use super::markdown::{blocks, spans, Block, ListItem};

pub fn to_html(markdown: &str) -> String {
    let mut out = String::new();
    for block in blocks(markdown) {
        match block {
            Block::Heading { level, text } => {
                let level = level.clamp(1, 6);
                out.push_str(&format!("<h{level}>{}</h{level}>", inline(&text)));
            }
            Block::Paragraph(text) => {
                out.push_str(&format!("<p>{}</p>", lines(&text)));
            }
            Block::List(items) => list(&mut out, &items),
            Block::Quote(text) => {
                out.push_str(&format!("<blockquote>{}</blockquote>", lines(&text)));
            }
            Block::Code { text, .. } => {
                out.push_str(&format!("<pre><code>{}</code></pre>", escape(&text)));
            }
            Block::Table { header, rows } => table(&mut out, &header, &rows),
            Block::Rule => out.push_str("<hr>"),
        }
    }
    out
}

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn lines(text: &str) -> String {
    text.split('\n')
        .map(inline)
        .collect::<Vec<_>>()
        .join("<br>")
}

fn safe_link(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("mailto:")
        || lower.starts_with('#')
}

fn inline(text: &str) -> String {
    let mut out = String::new();
    for span in spans(text) {
        let mut piece = escape(&span.text);
        if span.code {
            piece = format!("<code>{piece}</code>");
        }
        if span.bold {
            piece = format!("<strong>{piece}</strong>");
        }
        if span.italic {
            piece = format!("<em>{piece}</em>");
        }
        if span.strike {
            piece = format!("<del>{piece}</del>");
        }
        if let Some(url) = span.link.as_deref().filter(|u| safe_link(u)) {
            piece = format!("<a href=\"{}\">{piece}</a>", escape(url.trim()));
        }
        out.push_str(&piece);
    }
    out
}

fn list(out: &mut String, items: &[ListItem]) {
    let mut open: Vec<(usize, &str)> = Vec::new();
    for item in items {
        let tag = if item.marker == "•" { "ul" } else { "ol" };
        while open.last().is_some_and(|(depth, _)| *depth > item.depth) {
            if let Some((_, closing)) = open.pop() {
                out.push_str(&format!("</li></{closing}>"));
            }
        }
        match open.last() {
            Some((depth, current)) if *depth == item.depth && *current == tag => {
                out.push_str("</li>");
            }
            Some((depth, _)) if *depth == item.depth => {
                if let Some((_, closing)) = open.pop() {
                    out.push_str(&format!("</li></{closing}>"));
                }
                open.push((item.depth, tag));
                out.push_str(&format!("<{tag}>"));
            }
            _ => {
                open.push((item.depth, tag));
                out.push_str(&format!("<{tag}>"));
            }
        }
        out.push_str(&format!("<li>{}", inline(&item.text)));
    }
    while let Some((_, closing)) = open.pop() {
        out.push_str(&format!("</li></{closing}>"));
    }
}

fn table(out: &mut String, header: &[String], rows: &[Vec<String>]) {
    out.push_str("<table border=\"1\" cellspacing=\"0\" cellpadding=\"4\"><thead><tr>");
    for cell in header {
        out.push_str(&format!("<th>{}</th>", inline(cell)));
    }
    out.push_str("</tr></thead><tbody>");
    for row in rows {
        out.push_str("<tr>");
        for cell in row {
            out.push_str(&format!("<td>{}</td>", inline(cell)));
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table>");
}

#[cfg(test)]
#[path = "markdown_html_tests.rs"]
mod tests;
