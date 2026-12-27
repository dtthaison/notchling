use crate::wire::{ops, topics};
use serde_json::{Map, Value};
use std::cmp::Reverse;

pub const LEFT_OUT: &str = "leftOut";

enum Form {
    Rows,
    Lists(&'static [&'static str]),
}

fn form_of(name: &str) -> Option<Form> {
    match name {
        ops::SESSIONS_LIST
        | topics::SESSIONS_CHANGED
        | topics::SESSIONS_REMOTE_SHELL
        | topics::SESSIONS_REMOTE_CODEX => Some(Form::Rows),
        topics::SESSIONS_OTHERS => Some(Form::Lists(&["rows", "delegated"])),
        _ => None,
    }
}

const FINISHED: u8 = 2;

fn rank(row: &Value) -> u8 {
    if row.get("group").and_then(Value::as_str) != Some("completed") {
        return 0;
    }
    let Some(target) = row.get("target") else {
        return FINISHED;
    };
    match (target.get("process").is_some(), target.get("job").is_some()) {
        (true, _) => 0,
        (false, true) => 1,
        (false, false) => FINISHED,
    }
}

fn kept(rows: &[&Value], most: usize, room: usize) -> Vec<(usize, Vec<u8>)> {
    let mut order: Vec<(u8, Reverse<i64>, usize)> = rows
        .iter()
        .enumerate()
        .map(|(place, row)| {
            let since = row.get("sinceMs").and_then(Value::as_i64);
            (rank(row), Reverse(since.unwrap_or(0)), place)
        })
        .collect();
    order.sort_unstable();
    let mut out = Vec::new();
    let mut used = 0;
    for (rank, _, place) in order {
        if out.len() >= most {
            break;
        }
        let fits = serde_json::to_vec(rows[place])
            .ok()
            .filter(|bytes| used + bytes.len() <= room);
        match fits {
            Some(bytes) => {
                used += bytes.len() + 1;
                out.push((place, bytes));
            }
            None if rank == FINISHED => break,
            None => {}
        }
    }
    out.sort_unstable_by_key(|(place, _)| *place);
    out
}

pub fn newest(rows: Vec<Value>, most: usize, room: usize) -> Vec<Value> {
    let kept = kept(&rows.iter().collect::<Vec<_>>(), most, room);
    let mut places = kept.into_iter().map(|(place, _)| place).peekable();
    rows.into_iter()
        .enumerate()
        .filter_map(|(at, row)| places.next_if_eq(&at).map(|_| row))
        .collect()
}

fn opened<'a>(fields: impl Iterator<Item = (&'a String, &'a Value)>) -> Option<Vec<u8>> {
    let mut out = vec![b'{'];
    for (key, value) in fields {
        serde_json::to_writer(&mut out, key).ok()?;
        out.push(b':');
        serde_json::to_writer(&mut out, value).ok()?;
        out.push(b',');
    }
    Some(out)
}

pub(crate) fn shortened(
    name: &str,
    head: &Map<String, Value>,
    key: &str,
    data: &Value,
    max: usize,
) -> Option<Vec<u8>> {
    let mut out = opened(head.iter().filter(|(k, _)| *k != key && *k != LEFT_OUT))?;
    out.extend(format!("\"{LEFT_OUT}\":").bytes());
    let mut text = format!(",\"{key}\":").into_bytes();
    let mut lists: Vec<(Vec<u8>, &Vec<Value>)> = Vec::new();
    let end = match (form_of(name)?, data) {
        (Form::Rows, Value::Array(rows)) => {
            lists.push((text, rows));
            "}"
        }
        (Form::Lists(names), Value::Object(fields)) => {
            text.extend(opened(
                fields.iter().filter(|(k, _)| !names.contains(&k.as_str())),
            )?);
            for list in names {
                text.extend(format!("\"{list}\":").bytes());
                let rows = fields.get(*list)?.as_array()?;
                lists.push((std::mem::replace(&mut text, vec![b',']), rows));
            }
            "}}"
        }
        _ => return None,
    };
    let rows: Vec<&Value> = lists.iter().flat_map(|(_, rows)| rows.iter()).collect();
    let texts: usize = lists.iter().map(|(text, _)| text.len() + "[]".len()).sum();
    let around = out.len() + rows.len().to_string().len() + texts + end.len();
    let kept = kept(&rows, usize::MAX, max.checked_sub(around)?);
    out.extend((rows.len() - kept.len()).to_string().bytes());
    let mut kept = kept.into_iter().peekable();
    let mut until = 0;
    for (text, rows) in lists {
        until += rows.len();
        out.extend(text);
        out.push(b'[');
        let mut first = true;
        while let Some((_, bytes)) = kept.next_if(|(place, _)| *place < until) {
            if !std::mem::take(&mut first) {
                out.push(b',');
            }
            out.extend(bytes);
        }
        out.push(b']');
    }
    out.extend(end.bytes());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(id: &str, group: &str, since: i64) -> Value {
        json!({"id": id, "group": group, "sinceMs": since})
    }

    fn head(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap()
    }

    fn short(data: &Value, max: usize) -> Option<Value> {
        let line = shortened(
            topics::SESSIONS_CHANGED,
            &head(json!({"event": topics::SESSIONS_CHANGED})),
            "data",
            data,
            max,
        )?;
        assert!(line.len() <= max, "{} over {max}", line.len());
        Some(serde_json::from_slice(&line).unwrap())
    }

    fn ids(list: &Value) -> Vec<String> {
        list.as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn the_oldest_finished_rows_go_first_and_the_order_stays() {
        let mut held = row("held", "completed", 1);
        held["target"] = json!({"job": "held"});
        let list = json!([
            row("old", "completed", 10),
            row("live", "working", 1),
            row("new", "completed", 30),
            held,
            row("mid", "completed", 20),
        ]);
        let all = short(&list, 4096).unwrap();
        assert_eq!(all["data"], list);
        assert_eq!(all["leftOut"], 0);
        let mut seen = Vec::new();
        for max in (0..400).rev() {
            let Some(line) = short(&list, max) else {
                continue;
            };
            let got = ids(&line["data"]);
            assert_eq!(line["leftOut"], 5 - got.len());
            if seen.last() != Some(&got) {
                seen.push(got);
            }
        }
        let names = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            seen,
            [
                names(&["old", "live", "new", "held", "mid"]),
                names(&["live", "new", "held", "mid"]),
                names(&["live", "new", "held"]),
                names(&["live", "held"]),
                names(&["live", "new"]),
                names(&["live"]),
                names(&[]),
            ]
        );
    }

    #[test]
    fn an_open_idle_session_stays_before_newer_jobs_at_rest() {
        let mut open = row("open", "completed", 1);
        open["target"] = json!({"process": 7});
        let mut rows = vec![open];
        for n in 0..20 {
            let mut job = row(&format!("job{n}"), "completed", 100 + n);
            job["target"] = json!({"job": n});
            rows.push(job);
        }
        let left = newest(rows, 5, 10_000);
        assert_eq!(left.len(), 5);
        assert_eq!(left[0]["id"], "open");
    }

    #[test]
    fn a_huge_live_row_does_not_push_the_others_out() {
        let mut huge = row("huge", "working", 9);
        huge["detail"] = json!("x".repeat(5_000));
        let list = json!([huge, row("live", "working", 1), row("done", "completed", 2)]);
        let line = short(&list, 1_000).unwrap();
        assert_eq!(ids(&line["data"]), ["live", "done"]);
        assert_eq!(line["leftOut"], 1);
    }

    #[test]
    fn only_the_session_lists_have_a_form() {
        let event = head(json!({"event": "x"}));
        assert!(shortened("outbox.list", &event, "ok", &json!([]), 4096).is_none());
        assert!(shortened(ops::SESSIONS_LIST, &event, "ok", &json!({}), 4096).is_none());
        let odd = json!({"rows": []});
        assert!(shortened(topics::SESSIONS_OTHERS, &event, "data", &odd, 4096).is_none());
        let both = json!({"rows": [], "delegated": [], "a": 1});
        let line = shortened(topics::SESSIONS_OTHERS, &event, "data", &both, 4096).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&line).unwrap(),
            json!({"event": "x", "leftOut": 0, "data": both})
        );
    }

    #[test]
    fn newest_takes_so_many_rows_and_keeps_their_order() {
        let rows = vec![
            row("a", "completed", 1),
            row("b", "completed", 3),
            row("c", "completed", 2),
            row("d", "needsInput", 0),
        ];
        let two = newest(rows.clone(), 2, usize::MAX);
        assert_eq!(ids(&json!(two)), ["b", "d"]);
        assert_eq!(newest(rows.clone(), 9, usize::MAX), rows);
        let one = serde_json::to_vec(&rows[3]).unwrap().len();
        assert_eq!(ids(&json!(newest(rows, 9, one))), ["d"]);
    }
}
