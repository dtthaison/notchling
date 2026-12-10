use notchling_locale as t;
use serde_json::Value;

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
