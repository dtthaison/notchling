use super::{blocks, spans, Block, Span};

pub struct HtmlItem<'a> {
    pub marker: &'a str,
    pub depth: usize,
    pub html: String,
}

pub fn to_html(markdown: &str) -> String {
    let mut out = String::new();
    for block in blocks(markdown) {
        match block {
            Block::Heading { level, text } => out.push_str(&heading_html(level, &inline(&text))),
            Block::Paragraph(text) => out.push_str(&paragraph_html(&lines(&text))),
            Block::List(items) => {
                let items: Vec<HtmlItem> = items
                    .iter()
                    .map(|item| HtmlItem {
                        marker: &item.marker,
                        depth: item.depth,
                        html: inline(&item.text),
                    })
                    .collect();
                out.push_str(&list_html(&items));
            }
            Block::Quote(text) => out.push_str(&quote_html(&lines(&text))),
            Block::Code { text, .. } => out.push_str(&code_html(&text)),
            Block::Table { header, rows } => {
                let header: Vec<String> = header.iter().map(|c| inline(c)).collect();
                let rows: Vec<Vec<String>> = rows
                    .iter()
                    .map(|row| row.iter().map(|c| inline(c)).collect())
                    .collect();
                out.push_str(&table_html(&header, &rows));
            }
            Block::Rule => out.push_str("<hr>"),
        }
    }
    out
}

pub fn heading_html(level: usize, inner: &str) -> String {
    let level = level.clamp(1, 6);
    format!("<h{level}>{inner}</h{level}>")
}

pub fn paragraph_html(inner: &str) -> String {
    format!("<p>{inner}</p>")
}

pub fn quote_html(inner: &str) -> String {
    format!("<blockquote>{inner}</blockquote>")
}

pub fn code_html(text: &str) -> String {
    format!("<pre><code>{}</code></pre>", escape(text))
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
    spans_html(&spans(text))
}

pub fn spans_html(spans: &[Span]) -> String {
    let mut out = String::new();
    for span in spans {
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

pub fn list_html(items: &[HtmlItem]) -> String {
    let mut out = String::new();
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
        out.push_str(&format!("<li>{}", item.html));
    }
    while let Some((_, closing)) = open.pop() {
        out.push_str(&format!("</li></{closing}>"));
    }
    out
}

pub fn table_html(header: &[String], rows: &[Vec<String>]) -> String {
    let mut out = String::from("<table border=\"1\" cellspacing=\"0\" cellpadding=\"4\">");
    if !header.is_empty() {
        out.push_str("<thead><tr>");
        for cell in header {
            out.push_str(&format!("<th>{cell}</th>"));
        }
        out.push_str("</tr></thead>");
    }
    out.push_str("<tbody>");
    for row in rows {
        out.push_str("<tr>");
        for cell in row {
            out.push_str(&format!("<td>{cell}</td>"));
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table>");
    out
}

#[cfg(test)]
#[path = "html_tests.rs"]
mod tests;
