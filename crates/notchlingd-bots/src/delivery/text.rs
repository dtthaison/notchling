use serde_json::Value;

pub const NOT_WRITTEN: &str =
    "Nothing was written. Use notchling delivery config propose to open a pull request.";

const SHAS_SHOWN: usize = 5;

fn str_at<'a>(value: &'a Value, pointer: &str) -> &'a str {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .unwrap_or_default()
}

fn u64_at(value: &Value, pointer: &str) -> u64 {
    value
        .pointer(pointer)
        .and_then(Value::as_u64)
        .unwrap_or_default()
}

fn i64_at(value: &Value, pointer: &str) -> i64 {
    value
        .pointer(pointer)
        .and_then(Value::as_i64)
        .unwrap_or_default()
}

fn rate_at(value: &Value, pointer: &str) -> Option<f64> {
    value.pointer(pointer).and_then(Value::as_f64)
}

fn array_at<'a>(value: &'a Value, pointer: &str) -> &'a [Value] {
    value
        .pointer(pointer)
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
}

fn plural(n: u64, one: &str, many: &str) -> String {
    if n == 1 {
        format!("{n} {one}")
    } else {
        format!("{n} {many}")
    }
}

pub fn hours(seconds: u64) -> String {
    format!("{:.1} h", seconds as f64 / 3600.0)
}

pub fn short(seconds: u64) -> String {
    match seconds {
        0..=59 => format!("{seconds} s"),
        60..=3599 => format!("{} min", (seconds + 30) / 60),
        _ => hours(seconds),
    }
}

pub fn percent(rate: Option<f64>) -> String {
    match rate {
        Some(rate) => format!("{:.1}%", rate * 100.0),
        None => "no data".to_string(),
    }
}

pub fn signed(delta: i64) -> String {
    if delta == 0 {
        "0".to_string()
    } else {
        format!("{delta:+}")
    }
}

pub fn points(delta: Option<f64>) -> String {
    match delta {
        None => "no data".to_string(),
        Some(delta) if delta.abs() < 0.0005 => "unchanged".to_string(),
        Some(delta) => format!("{:+.1} points", delta * 100.0),
    }
}

pub fn age(now: u64, at: u64) -> String {
    let gap = now.saturating_sub(at);
    match gap {
        0..=59 => "just now".to_string(),
        60..=3599 => format!("{} min ago", gap / 60),
        3600..=86_399 => format!("{} h ago", gap / 3600),
        _ => format!("{} ago", plural(gap / 86_400, "day", "days")),
    }
}

fn spread(project: &Value, pointer: &str) -> String {
    let count = u64_at(project, &format!("{pointer}/count"));
    let p50 = project
        .pointer(&format!("{pointer}/p50"))
        .and_then(Value::as_u64);
    let p90 = project
        .pointer(&format!("{pointer}/p90"))
        .and_then(Value::as_u64);
    match (p50, p90) {
        (Some(p50), Some(p90)) => format!(
            "p50 {}  p90 {}  ({})",
            hours(p50),
            hours(p90),
            plural(count, "sample", "samples")
        ),
        _ => "no data".to_string(),
    }
}

fn compact(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn project_lines(project: &Value) -> Vec<String> {
    let mut out = vec![format!(
        "{} on {}: the last {}, read in {}",
        str_at(project, "/project"),
        str_at(project, "/branch"),
        plural(u64_at(project, "/days"), "day", "days"),
        str_at(project, "/week"),
    )];
    out.push(format!("  Merged: {}", u64_at(project, "/metrics/merged")));
    out.push("  Merged per week".to_string());
    for week in array_at(project, "/metrics/throughput") {
        out.push(format!(
            "    {}  {}",
            str_at(week, "/week"),
            u64_at(week, "/merged")
        ));
    }
    out.push(format!(
        "  Pull request to merge: {}",
        spread(project, "/metrics/prToMerge")
    ));
    out.push(format!(
        "  Issue to merge: {}",
        spread(project, "/metrics/issueToMerge")
    ));
    let ci = array_at(project, "/metrics/ci");
    if ci.is_empty() {
        out.push("  CI time: no finished runs".to_string());
    } else {
        out.push("  CI time".to_string());
        for workflow in ci {
            out.push(format!(
                "    {}  {}  p50 {}  p90 {}",
                str_at(workflow, "/workflow"),
                plural(u64_at(workflow, "/runs"), "run", "runs"),
                short(u64_at(workflow, "/p50")),
                short(u64_at(workflow, "/p90")),
            ));
        }
    }
    out.push(format!(
        "  Flaky: {} ({} of {} checked)",
        percent(rate_at(project, "/metrics/flake/rate")),
        u64_at(project, "/metrics/flake/flaky"),
        u64_at(project, "/metrics/flake/pairs"),
    ));
    let red = u64_at(project, "/metrics/mainRed/count");
    let shas: Vec<&str> = array_at(project, "/metrics/mainRed/shas")
        .iter()
        .filter_map(Value::as_str)
        .take(SHAS_SHOWN)
        .collect();
    if red == 0 {
        out.push("  Default branch red: 0".to_string());
    } else {
        out.push(format!("  Default branch red: {red}  {}", shas.join(", ")));
    }
    out.push(format!(
        "  Default branch cancelled: {}",
        u64_at(project, "/metrics/mainCancelled")
    ));
    out.push(format!(
        "  Pull requests per issue: {} ({} linked, {} with no issue)",
        rate_at(project, "/metrics/prsPerIssue/ratio")
            .map_or("no data".to_string(), |r| format!("{r:.1}")),
        u64_at(project, "/metrics/prsPerIssue/linked"),
        u64_at(project, "/metrics/prsPerIssue/unlinked"),
    ));
    out.push(format!(
        "  Follow-up fixes: {} ({} of {} within {} days)",
        percent(rate_at(project, "/metrics/followUps/rate")),
        u64_at(project, "/metrics/followUps/count"),
        u64_at(project, "/metrics/followUps/of"),
        u64_at(project, "/metrics/followUps/windowDays"),
    ));
    for note in array_at(project, "/notes").iter().filter_map(Value::as_str) {
        out.push(format!("  Note: {note}"));
    }
    out
}

pub fn metrics(reply: &Value) -> String {
    let mut lines: Vec<String> = Vec::new();
    for project in array_at(reply, "/projects") {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.extend(project_lines(project));
    }
    for error in array_at(reply, "/errors") {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.push(format!(
            "{}: not read. {}",
            str_at(error, "/project"),
            str_at(error, "/message")
        ));
    }
    lines.join("\n")
}

fn summary_line(snapshot: &Value) -> String {
    format!(
        "  merged {}, main red {}, flaky {}, cancelled {}, follow-ups {}",
        u64_at(snapshot, "/metrics/merged"),
        u64_at(snapshot, "/metrics/mainRed/count"),
        percent(rate_at(snapshot, "/metrics/flake/rate")),
        u64_at(snapshot, "/metrics/mainCancelled"),
        percent(rate_at(snapshot, "/metrics/followUps/rate")),
    )
}

pub fn status(reply: &Value, now: u64) -> String {
    let mut lines: Vec<String> = Vec::new();
    let rows = array_at(reply, "/projects");
    if rows.is_empty() {
        lines.push("No delivery numbers are kept yet.".to_string());
    }
    for row in rows {
        let project = str_at(row, "/project");
        let last = row.get("last").filter(|v| !v.is_null());
        let Some(last) = last else {
            lines.push(format!("{project}: nothing kept yet"));
            lines.extend(crate::delivery_text_sources::unknown_lines(row));
            lines.extend(crate::delivery_ops::evidence_view::lines(row));
            lines.extend(crate::delivery_ops::evidence_view::shadow_line(row));
            continue;
        };
        let partial = if last.get("complete").and_then(Value::as_bool) == Some(false) {
            ", partly read"
        } else {
            ""
        };
        lines.push(format!(
            "{project}: read {} ({}, {}{partial})",
            age(now, u64_at(last, "/at")),
            str_at(last, "/week"),
            plural(u64_at(last, "/days"), "day", "days"),
        ));
        lines.push(summary_line(last));
        match (row.get("trend"), row.get("previous")) {
            (Some(trend), _) if trend.is_object() => lines.push(format!(
                "  since the one before: merged {}, main red {}, flaky {}",
                signed(i64_at(trend, "/merged")),
                signed(i64_at(trend, "/mainRed")),
                points(rate_at(trend, "/flakeRate")),
            )),
            (_, Some(previous)) if previous.is_object() => {
                lines.push("  the one before covered other days: no comparison".to_string());
            }
            _ => lines.push("  nothing before it to compare with".to_string()),
        }
        lines.extend(crate::delivery_text_sources::lines(row));
        lines.extend(crate::delivery_text_sources::unknown_lines(row));
        lines.extend(crate::delivery_ops::evidence_view::lines(row));
        lines.extend(crate::delivery_ops::evidence_view::shadow_line(row));
    }
    if let Some(hint) = reply.get("hint").and_then(Value::as_str) {
        lines.push(hint.to_string());
    }
    lines.join("\n")
}

fn state_line(reply: &Value) -> String {
    let state = str_at(reply, "/state");
    let tail = match state {
        "missing" => " (the file is not there; defaults are shown)",
        "broken" => " (defaults are shown)",
        _ => "",
    };
    format!(
        "{}: {} on {} is {state}{tail}",
        str_at(reply, "/project"),
        str_at(reply, "/path"),
        str_at(reply, "/branch"),
    )
}

pub fn config_get(reply: &Value, key: Option<&str>) -> String {
    let mut lines = vec![state_line(reply)];
    if let Some(problem) = reply.get("problem").and_then(Value::as_str) {
        lines.push(format!("Problem: {problem}"));
    }
    let unknown: Vec<&str> = array_at(reply, "/unknown")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    if !unknown.is_empty() {
        lines.push(format!("Unknown keys: {}", unknown.join(", ")));
    }
    match (key, reply.get("value")) {
        (Some(key), Some(value)) => lines.push(format!("{key} = {}", compact(value))),
        _ => {
            let whole = reply.get("config").cloned().unwrap_or(Value::Null);
            lines.push(serde_json::to_string_pretty(&whole).unwrap_or_else(|_| whole.to_string()));
        }
    }
    lines.join("\n")
}

pub fn config_propose(reply: &Value) -> String {
    let mut lines = Vec::new();
    let what = if reply.get("adopt").and_then(Value::as_bool) == Some(true) {
        "Opened the first delivery.json pull request"
    } else {
        "Opened a pull request for delivery.json"
    };
    lines.push(format!("{what}: {}", str_at(reply, "/pull/url")));
    for change in array_at(reply, "/changes") {
        lines.push(format!(
            "  {}: {} -> {}",
            str_at(change, "/key"),
            compact(change.get("from").unwrap_or(&Value::Null)),
            compact(change.get("to").unwrap_or(&Value::Null)),
        ));
    }
    lines.push(format!(
        "The default branch ({}) is unchanged. The change takes effect once the pull request lands.",
        str_at(reply, "/pull/base")
    ));
    lines.join("\n")
}

pub fn config_set(reply: &Value) -> String {
    let mut lines = vec![state_line(reply)];
    let edit = reply.get("edit").cloned().unwrap_or(Value::Null);
    let changes = array_at(&edit, "/changes");
    if changes.is_empty() {
        lines.push("No change: the file already says this.".to_string());
    } else {
        lines.push("Changes".to_string());
        for change in changes {
            lines.push(format!(
                "  {}: {} -> {}",
                str_at(change, "/key"),
                compact(change.get("from").unwrap_or(&Value::Null)),
                compact(change.get("to").unwrap_or(&Value::Null)),
            ));
        }
    }
    let unknown: Vec<&str> = array_at(&edit, "/unknown")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    if !unknown.is_empty() {
        lines.push(format!("Unknown keys kept: {}", unknown.join(", ")));
    }
    lines.push(format!("New {}:", str_at(&edit, "/path")));
    lines.push(str_at(&edit, "/content").trim_end().to_string());
    lines.push(NOT_WRITTEN.to_string());
    lines.join("\n")
}

fn tally_line(value: &Value, pointer: &str) -> String {
    format!(
        "T0 {}, T1 {}, T2 {}",
        u64_at(value, &format!("{pointer}/T0")),
        u64_at(value, &format!("{pointer}/T1")),
        u64_at(value, &format!("{pointer}/T2")),
    )
}

pub fn config_preview(reply: &Value) -> String {
    let count = u64_at(reply, "/count");
    let mut lines = vec![format!(
        "The last {} merged on {}, judged by {}:",
        plural(count, "pull request", "pull requests"),
        str_at(reply, "/branch"),
        str_at(reply, "/judged"),
    )];
    lines.push(format!("  Now:   {}", tally_line(reply, "/before")));
    lines.push(format!("  After: {}", tally_line(reply, "/after")));
    let moved = array_at(reply, "/moved");
    if moved.is_empty() {
        lines.push("No pull request would change tier.".to_string());
    }
    for row in moved {
        lines.push(format!(
            "  #{} {} -> {}  {} ({} lines, {})",
            u64_at(row, "/number"),
            str_at(row, "/from"),
            str_at(row, "/to"),
            str_at(row, "/title"),
            u64_at(row, "/lines"),
            plural(u64_at(row, "/files"), "file", "files"),
        ));
    }
    if reply.get("complete").and_then(Value::as_bool) == Some(false) {
        lines.push("Only part of the history was read.".to_string());
    }
    lines.push(NOT_WRITTEN.to_string());
    lines.join("\n")
}

fn numbers_at(value: &Value, pointer: &str) -> String {
    let list: Vec<String> = array_at(value, pointer)
        .iter()
        .filter_map(Value::as_u64)
        .map(|n| format!("#{n}"))
        .collect();
    list.join(" ")
}

fn landing_line(landing: &Value) -> Option<String> {
    let pulls = numbers_at(landing, "/pulls");
    let failed: Vec<&str> = array_at(landing, "/failed")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let failed = failed.join(", ");
    let revert = u64_at(landing, "/revert");
    let why = str_at(landing, "/why");
    Some(match str_at(landing, "/state") {
        "watching" => format!("  watching main after {pulls}"),
        "rerun" if failed.is_empty() => {
            format!("  main gave no result after {pulls}: the checks run again")
        }
        "rerun" => format!("  main failed {failed} after {pulls}: it runs again"),
        "broken" if !why.is_empty() => {
            format!("  main failed {failed} after {pulls}: a person has to look ({why})")
        }
        "broken" if revert != 0 => {
            format!("  main failed {failed} after {pulls}: #{revert} takes it back")
        }
        "broken" => format!("  main failed {failed} after {pulls}: it is taken back"),
        "reverted" => format!("  main failed {failed} after {pulls}: #{revert} took it back"),
        _ => return None,
    })
}

pub fn train_status(reply: &Value) -> String {
    let on = reply.get("on").and_then(Value::as_bool) == Some(true);
    let mut lines = vec![if on {
        "The train is on.".to_string()
    } else {
        "The train is off.".to_string()
    }];
    for row in array_at(reply, "/projects") {
        let project = str_at(row, "/project");
        lines.push(format!(
            "{project}: {}, batch {}, {} landed",
            str_at(row, "/position"),
            u64_at(row, "/size"),
            u64_at(row, "/landed"),
        ));
        let run = numbers_at(row, "/run/pulls");
        if !run.is_empty() {
            lines.push(format!("  in the run: {run}"));
        }
        if u64_at(row, "/run/waitsSince") != 0 {
            lines.push("  waits for the checks of the last landing on main".to_string());
        }
        lines.extend(array_at(row, "/landings").iter().filter_map(landing_line));
        if let Some(reason) = row.pointer("/held/project").and_then(Value::as_str) {
            lines.push(format!("  held: {reason}"));
        }
        for held in array_at(row, "/held/prs") {
            lines.push(format!(
                "  #{} held: {}",
                u64_at(held, "/pr"),
                str_at(held, "/reason")
            ));
        }
        let ejected: Vec<String> = array_at(row, "/ejected")
            .iter()
            .map(|e| format!("#{}", u64_at(e, "/pr")))
            .collect();
        if !ejected.is_empty() {
            lines.push(format!("  sent back: {}", ejected.join(" ")));
        }
        let last = str_at(row, "/last");
        if !last.is_empty() {
            lines.push(format!("  last: {last}"));
        }
    }
    if let Some(hint) = reply.get("hint").and_then(Value::as_str) {
        lines.push(hint.to_string());
    }
    lines.join("\n")
}

pub fn gate_status(reply: &Value) -> String {
    let on = reply.get("on").and_then(Value::as_bool) == Some(true);
    let mut lines = vec![if on {
        "The train is on: the gate is posted.".to_string()
    } else {
        "The train is off: no gate is posted.".to_string()
    }];
    for row in array_at(reply, "/projects") {
        let project = str_at(row, "/project");
        lines.push(format!(
            "{project}: {} posted now",
            u64_at(row, "/postedNow")
        ));
        let error = str_at(row, "/error");
        if !error.is_empty() {
            lines.push(format!("  problem: {error}"));
        }
        for pr in array_at(row, "/prs") {
            let tier = str_at(pr, "/tier");
            let tier = if tier.is_empty() { "-" } else { tier };
            let posted = if pr.get("posted").and_then(Value::as_bool) == Some(true) {
                "posted"
            } else {
                "not posted"
            };
            lines.push(format!(
                "  #{} {tier} {posted}: {}",
                u64_at(pr, "/pr"),
                str_at(pr, "/reason")
            ));
        }
    }
    if let Some(hint) = reply.get("hint").and_then(Value::as_str) {
        lines.push(hint.to_string());
    }
    lines.join("\n")
}

pub fn budget(reply: &Value) -> String {
    use notchling_locale::delivery as w;
    let project = str_at(reply, "/project");
    if reply.get("limited").and_then(Value::as_bool) != Some(true) {
        return w::budget_none(project);
    }
    let mut lines = vec![w::budget_head(project)];
    for (key, label) in [
        ("dailyTokens", w::budget_label_daily_tokens()),
        ("weeklyTokens", w::budget_label_weekly_tokens()),
        ("dailyDollars", w::budget_label_daily_dollars()),
        ("weeklyDollars", w::budget_label_weekly_dollars()),
    ] {
        let cap = reply.pointer(&format!("/budget/{key}"));
        if cap.and_then(Value::as_f64).is_some_and(|n| n > 0.0) {
            lines.push(w::budget_cap(label, &compact(cap.unwrap_or(&Value::Null))));
        }
    }
    let dollars = |pointer: &str| {
        format!(
            "{:.2}",
            reply
                .pointer(pointer)
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
        )
    };
    lines.push(w::budget_spent_line(
        &u64_at(reply, "/totals/dayTokens").to_string(),
        &dollars("/totals/dayDollars"),
        &u64_at(reply, "/totals/weekTokens").to_string(),
        &dollars("/totals/weekDollars"),
    ));
    if reply.get("readable").and_then(Value::as_bool) != Some(true) {
        lines.push(w::budget_unreadable().to_string());
    } else if reply.get("held").and_then(Value::as_bool) == Some(true) {
        lines.push(w::budget_held(
            &u64_at(reply, "/spent/resetsAt").to_string(),
        ));
    } else {
        lines.push(w::budget_not_spent().to_string());
    }
    lines.join("\n")
}

pub fn merge_status(reply: &Value) -> String {
    let on = reply.get("on").and_then(Value::as_bool) == Some(true);
    let mut lines = vec![format!(
        "The merge switch is {}.",
        if on { "on" } else { "off" }
    )];
    let missing = array_at(reply, "/missing");
    if missing.is_empty() {
        lines.push("No condition is missing: the user may turn it on.".to_string());
    } else {
        lines.push("It can't be turned on yet. Missing:".to_string());
        for row in missing {
            lines.push(format!("  {}", str_at(row, "/text")));
        }
    }
    if let Some(shadow) = reply.get("shadow") {
        lines.push(self::shadow(shadow));
    }
    lines.join("\n")
}

pub fn merge_off(reply: &Value) -> String {
    if reply.get("changed").and_then(Value::as_bool) == Some(true) {
        "The merge switch is off.".to_string()
    } else {
        "The merge switch was already off.".to_string()
    }
}

fn shadow_level(name: &str, level: &Value, lines: &mut Vec<String>) {
    let count = |key: &str| u64_at(level, &format!("/counts/{key}"));
    lines.push(format!(
        "{name}: {} would merge, {} would not.",
        count("wouldMerge"),
        count("wouldNot"),
    ));
    lines.push(format!(
        "The maintainer merged {}, closed {} and has {} open: {} agree, {} disagree.",
        count("merged"),
        count("closed"),
        count("open"),
        count("agree"),
        count("disagree"),
    ));
    let compared = level.get("compared").and_then(Value::as_bool) == Some(true);
    lines.push(if compared {
        "The comparison is long enough.".to_string()
    } else {
        "The comparison is not long enough yet.".to_string()
    });
    for row in array_at(level, "/disagreements") {
        let would = if row.get("wouldMerge").and_then(Value::as_bool) == Some(true) {
            "would merge".to_string()
        } else {
            let because: Vec<&str> = array_at(row, "/because")
                .iter()
                .filter_map(Value::as_str)
                .collect();
            format!("would not, because: {}", because.join(", "))
        };
        lines.push(format!(
            "  {} #{}: {would}; the maintainer {}",
            str_at(row, "/project"),
            u64_at(row, "/pull"),
            str_at(row, "/end"),
        ));
    }
}

fn shadow_pass(reply: &Value) -> Option<String> {
    let last = reply.get("lastPass").filter(|last| last.is_object())?;
    let how = if last.get("complete").and_then(Value::as_bool) == Some(true) {
        "complete".to_string()
    } else {
        format!("incomplete: {}", str_at(last, "/error"))
    };
    Some(format!(
        "Last pass: {}, {}, {how}",
        str_at(last, "/project"),
        age(u64_at(reply, "/now"), u64_at(last, "/at")),
    ))
}

pub fn shadow(reply: &Value) -> String {
    let needed = u64_at(reply, "/minDays");
    let mut lines = vec![format!(
        "Shadow: {} seen over {} days; {} of {needed} days with a complete pass.",
        u64_at(reply, "/counts/seen"),
        u64_at(reply, "/days"),
        u64_at(reply, "/passes").min(needed),
    )];
    shadow_level("Tiered", reply, &mut lines);
    if let Some(full) = reply.get("full") {
        shadow_level("Full", full, &mut lines);
    }
    let waiting = u64_at(reply, "/pending/pulls");
    if waiting > 0 {
        let items: Vec<&str> = array_at(reply, "/pending/items")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        lines.push(format!(
            "Pending on {}: {}",
            plural(waiting, "pull request", "pull requests"),
            items.join(", ")
        ));
    }
    lines.extend(crate::delivery_ops::evidence_view::review_lines(reply));
    lines.extend(shadow_pass(reply));
    if let Some(hint) = reply.get("hint").and_then(Value::as_str) {
        lines.push(hint.to_string());
    }
    lines.join("\n")
}

pub fn train_run(reply: &Value) -> String {
    let on = reply.get("on").and_then(Value::as_bool) == Some(true);
    if !on {
        return "The train is off.".to_string();
    }
    let mut lines = vec!["The train is on.".to_string()];
    for row in array_at(reply, "/projects") {
        let project = str_at(row, "/project");
        let steps: Vec<&str> = array_at(row, "/steps")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        lines.push(format!(
            "{project}: {} ({})",
            str_at(row, "/position"),
            steps.join(", then ")
        ));
        for note in array_at(row, "/notes").iter().filter_map(Value::as_str) {
            lines.push(format!("  {note}"));
        }
        if let Some(error) = row.get("error").and_then(Value::as_str) {
            lines.push(format!("  stopped: {error}"));
        }
    }
    lines.join("\n")
}

pub fn train_hold(reply: &Value) -> String {
    let project = str_at(reply, "/project");
    let what = match reply.get("pr").and_then(Value::as_u64) {
        Some(pr) => format!("#{pr} in {project}"),
        None => project.to_string(),
    };
    if reply.get("held").and_then(Value::as_bool) == Some(true) {
        format!("{what} is held: {}", str_at(reply, "/reason"))
    } else {
        format!("{what} is not held any more.")
    }
}

pub fn train_ask(reply: &Value) -> String {
    let state = str_at(reply, "/state");
    let id = str_at(reply, "/request/id");
    format!("Asked the user: the card is {state} ({id}). Nothing changes until they allow it.")
}

fn pulls_line(value: &Value) -> String {
    array_at(value, "/prs")
        .iter()
        .filter_map(Value::as_u64)
        .map(|n| format!("#{n}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn window_line(label: &str, value: &Value) -> String {
    format!(
        "{label}: {} landed in {}, {} sent back, {} held",
        plural(u64_at(value, "/prs"), "pull request", "pull requests"),
        plural(u64_at(value, "/batches"), "batch", "batches"),
        u64_at(value, "/ejected"),
        u64_at(value, "/held"),
    )
}

pub fn train_log(reply: &Value, now: u64) -> String {
    let mut lines = Vec::new();
    for event in array_at(reply, "/events") {
        let prs = pulls_line(event);
        let reason = str_at(event, "/reason");
        let mut line = format!(
            "{}  {}  {}",
            age(now, u64_at(event, "/at")),
            str_at(event, "/project"),
            str_at(event, "/kind"),
        );
        if !prs.is_empty() {
            line.push_str(&format!(" {prs}"));
        }
        if !reason.is_empty() {
            line.push_str(&format!(": {reason}"));
        }
        lines.push(line);
    }
    if let Some(hint) = reply.get("hint").and_then(Value::as_str) {
        lines.push(hint.to_string());
    }
    lines.push(window_line("7 days", &reply["metrics"]["last7"]));
    lines.push(window_line("30 days", &reply["metrics"]["last30"]));
    let median = match reply
        .pointer("/metrics/medianWaitSeconds")
        .and_then(Value::as_u64)
    {
        Some(seconds) => short(seconds),
        None => "not known yet".to_string(),
    };
    lines.push(format!("Median wait from approval to land: {median}"));
    lines.join("\n")
}

pub fn quarantine_list(reply: &Value) -> String {
    let project = str_at(reply, "/project");
    let entries = array_at(reply, "/entries");
    let path = str_at(reply, "/path");
    match str_at(reply, "/state") {
        "missing" => return format!("{project} has no {path}: nothing is quarantined."),
        "broken" => {
            return format!(
                "{project}: {path} can't be read: {}",
                str_at(reply, "/problem")
            )
        }
        _ => {}
    }
    let mut lines = vec![format!(
        "{project}: {} of {} quarantined ({path} on {})",
        entries.len(),
        u64_at(reply, "/max"),
        str_at(reply, "/branch")
    )];
    for entry in entries {
        let os = match str_at(entry, "/os") {
            "" => String::new(),
            os => format!(" on {os}"),
        };
        let ended = if entry.get("expired").and_then(Value::as_bool) == Some(true) {
            "ended"
        } else {
            "until"
        };
        lines.push(format!(
            "  {} ({}{os}): #{}, {ended} {}",
            str_at(entry, "/test"),
            str_at(entry, "/check"),
            u64_at(entry, "/issue"),
            str_at(entry, "/expires")
        ));
    }
    lines.join("\n")
}

pub fn quarantine_remove(reply: &Value) -> String {
    let tests: Vec<&str> = array_at(reply, "/removed")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    format!(
        "Opened a pull request that takes {} out of the quarantine: {}\nThe default branch ({}) is unchanged. The test runs again once the pull request lands.",
        tests.join(", "),
        str_at(reply, "/pull/url"),
        str_at(reply, "/pull/base")
    )
}
