use notchling_locale as t;
use serde_json::Value;

fn texts(origin: &Value, key: &str) -> Vec<String> {
    origin
        .get(key)
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn why(origin: &Value) -> Option<String> {
    let set = origin
        .get("set")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let text = match origin.get("why").and_then(Value::as_str)? {
        "no_folder" => t::delivery::sources_why_no_folder().to_string(),
        "no_main_checkout" => t::delivery::sources_why_no_main_checkout().to_string(),
        "other_path" => t::delivery::sources_why_other_path().to_string(),
        "no_checks_file" => t::delivery::sources_why_no_checks_file().to_string(),
        "checks_broken" => t::delivery::sources_why_checks_broken().to_string(),
        "ci_broken" => t::delivery::sources_why_ci_broken().to_string(),
        "no_ci" => t::delivery::sources_why_no_ci().to_string(),
        "not_approved" => t::delivery::sources_why_not_approved(set),
        "changed" => t::delivery::sources_why_changed(set),
        "set_broken" => t::delivery::sources_why_set_broken(set),
        _ => return None,
    };
    Some(text)
}

fn place(origin: &Value) -> String {
    match origin.get("from").and_then(Value::as_str) {
        Some("checks") => {
            let sets = texts(origin, "sets").join(", ");
            let names = texts(origin, "names").join(", ");
            t::delivery::sources_from_checks(&sets, &names)
        }
        _ => t::delivery::sources_from_delivery().to_string(),
    }
}

pub fn lines(row: &Value) -> Vec<String> {
    let Some(sources) = row.get("sources").filter(|v| v.is_object()) else {
        return Vec::new();
    };
    let labels = [
        ("checksPr", t::delivery::sources_pr()),
        ("checksTrain", t::delivery::sources_train()),
    ];
    let mut out = vec![format!("  {}", t::delivery::sources_heading())];
    for (key, label) in labels {
        let Some(origin) = sources.get(key).filter(|v| v.is_object()) else {
            continue;
        };
        let line = match why(origin) {
            Some(why) => format!("    {label}: {} ({why})", place(origin)),
            None => format!("    {label}: {}", place(origin)),
        };
        out.push(line);
    }
    out
}

pub fn unverifiable_text(why: &Value) -> String {
    let field = |key: &str| {
        why.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    match why.get("why").and_then(Value::as_str).unwrap_or_default() {
        "config_unreadable" => t::delivery::unverifiable_config_unreadable().to_string(),
        "workflows_unreadable" => t::delivery::unverifiable_workflows_unreadable().to_string(),
        "workflow_unparsable" => t::delivery::unverifiable_workflow_unparsable(&field("file")),
        "not_default_branch" => {
            t::delivery::unverifiable_not_default_branch(&field("branch"), &field("default"))
        }
        "local_changes" => t::delivery::unverifiable_local_changes(&field("file")),
        "git_failed" => t::delivery::unverifiable_git_failed().to_string(),
        "no_remote_branch" => t::delivery::unverifiable_no_remote_branch(&field("default")),
        "not_pushed" => t::delivery::unverifiable_not_pushed(&field("default")),
        "filtered_trigger" => {
            t::delivery::unverifiable_filtered_trigger(&field("file"), &field("filter"))
        }
        _ => t::delivery::unverifiable_no_checkout().to_string(),
    }
}

pub fn unknown_lines(row: &Value) -> Vec<String> {
    if let Some(why) = row.get("checksUnverifiable") {
        return vec![format!(
            "  {}",
            t::delivery::unverifiable_status(&unverifiable_text(why))
        )];
    }
    let mut out = Vec::new();
    let unsure = row
        .get("unsureChecks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for item in &unsure {
        let name = item.get("name").and_then(Value::as_str).unwrap_or_default();
        let field = item
            .get("field")
            .and_then(Value::as_str)
            .unwrap_or_default();
        out.push(format!(
            "  {}",
            t::delivery::unsure_check_row(name, field, &unverifiable_text(item))
        ));
    }
    let Some(list) = row
        .get("unknownChecks")
        .and_then(Value::as_array)
        .filter(|list| !list.is_empty())
    else {
        return out;
    };
    out.push(format!("  {}", t::delivery::unknown_checks_heading()));
    for item in list {
        let name = item.get("name").and_then(Value::as_str).unwrap_or_default();
        let field = item
            .get("field")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let line = match item.get("from").and_then(Value::as_str) {
            Some("checks") => t::delivery::unknown_checks_row_checks(name, field),
            _ => t::delivery::unknown_checks_row(name, field),
        };
        out.push(format!("    {line}"));
    }
    out
}

#[cfg(test)]
#[path = "delivery_text_sources_tests.rs"]
mod delivery_text_sources_tests;
