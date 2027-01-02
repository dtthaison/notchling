use notchling_locale as t;
use serde_json::Value;

pub const RULED_LINES: usize = 8;
pub const RULED_CHARS: usize = 4_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuledPart {
    pub quote: bool,
    pub text: String,
}

pub fn parts(args: &Value) -> Option<Vec<RuledPart>> {
    let mut out = Vec::new();
    for p in args.get("parts")?.as_array()? {
        let quote = match p.get("kind")?.as_str()? {
            "quote" => true,
            "line" => false,
            _ => return None,
        };
        let text = p.get("text")?.as_str()?.to_owned();
        out.push(RuledPart { quote, text });
    }
    (!out.is_empty()).then_some(out)
}

pub fn head(line: &str, args: &Value) -> Option<String> {
    parts(args)?;
    let bot = args.get("bot").and_then(Value::as_str)?;
    let bot = crate::bots::reviews::plain(bot, 64);
    if bot.is_empty() {
        return None;
    }
    match line {
        "consent-bots-skill" => Some(t::consent::bots_skill_head(&bot)),
        "consent-bots-soul" => Some(t::consent::bots_soul_head(&bot)),
        _ => None,
    }
}

pub fn of(view: &Value) -> Vec<RuledPart> {
    view.get("facts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|fact| {
            let line = fact.get("line").and_then(Value::as_str)?;
            let args = fact.get("args")?;
            head(line, args)?;
            parts(args)
        })
        .flatten()
        .collect()
}

pub fn capped(parts: &[RuledPart], all: bool) -> (Vec<RuledPart>, usize) {
    if all {
        return (parts.to_vec(), 0);
    }
    let (mut lines, mut chars, mut hidden) = (RULED_LINES, RULED_CHARS, 0);
    let mut out = Vec::new();
    for part in parts {
        if !part.quote {
            out.push(part.clone());
            continue;
        }
        let mut kept = Vec::new();
        for line in part.text.lines() {
            let n = line.chars().count();
            if lines == 0 || chars == 0 {
                hidden += 1;
            } else if n > chars {
                kept.push(format!(
                    "{}\u{2026}",
                    line.chars().take(chars).collect::<String>()
                ));
                hidden += 1;
                chars = 0;
            } else {
                kept.push(line.to_owned());
                lines -= 1;
                chars -= n;
            }
        }
        if !kept.is_empty() {
            out.push(RuledPart {
                quote: true,
                text: kept.join("\n"),
            });
        }
    }
    (out, hidden)
}

pub fn holds_allow(ruled: &[RuledPart], all: bool) -> bool {
    !all && capped(ruled, false).1 > 0
}

pub fn unreadable(view: &Value) -> bool {
    view.get("facts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .any(|fact| {
            let line = fact.get("line").and_then(Value::as_str);
            let args = fact.get("args").unwrap_or(&Value::Null);
            let unseen = |line: &str| super::consent_family::fact_line(line, args).is_none();
            match line {
                Some("consent-bots-skill" | "consent-bots-soul") => {
                    parts(args).is_none() && args.get("text").and_then(Value::as_str).is_none()
                }
                Some(line @ ("consent-checks-undo" | "consent-checks-undo-line")) => unseen(line),
                _ => false,
            }
        })
}
