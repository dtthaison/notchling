use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    pub number: u64,
    pub title: String,
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Counts {
    pub count: u64,
    pub before: [u64; 3],
    pub after: [u64; 3],
    pub moved: Vec<Moved>,
    pub complete: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tiering {
    Checking,
    Failed(String),
    Ready(Counts),
}

fn tally(reply: &Value, name: &str) -> [u64; 3] {
    let at = |tier: &str| {
        reply
            .get(name)
            .and_then(|t| t.get(tier))
            .and_then(Value::as_u64)
            .unwrap_or(0)
    };
    [at("T0"), at("T1"), at("T2")]
}

fn text(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

pub fn parse(reply: &Value) -> Counts {
    let moved = reply
        .get("moved")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|row| {
                    Some(Moved {
                        number: row.get("number")?.as_u64()?,
                        title: text(row, "title"),
                        from: text(row, "from"),
                        to: text(row, "to"),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Counts {
        count: reply.get("count").and_then(Value::as_u64).unwrap_or(0),
        before: tally(reply, "before"),
        after: tally(reply, "after"),
        moved,
        complete: reply
            .get("complete")
            .and_then(Value::as_bool)
            .unwrap_or(true),
    }
}
