use super::*;
use crate::delegate::options::waiting_since;

pub fn wants_for(args: &[String]) -> bool {
    args.iter().any(|a| a == "--for" || a.starts_with("--for="))
}

pub fn needs_the_caller(args: &[String], deps: &Deps) -> bool {
    wants_for(args) && (deps.new_choice || args.iter().any(|a| a == "--explain"))
}

pub fn run_for(args: &[String], json: bool, deps: &Deps, out: &mut dyn Write) -> i32 {
    let roles = Roles::load(deps.catalog_file.as_deref());
    let mut role: Option<String> = None;
    let mut json = json;
    let mut extra: Option<&String> = None;
    let mut ask = Ask::default();
    let mut writers: Vec<String> = Vec::new();
    let mut since: Option<String> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--for" {
            role = Some(it.next().cloned().unwrap_or_default());
        } else if let Some(r) = a.strip_prefix("--for=") {
            role = Some(r.to_string());
        } else if a == "--json" {
            json = true;
        } else if a == "--explain" {
            ask.explain = true;
        } else if a == "--urgent" {
            ask.urgent = true;
        } else if a == "--waiting-since" {
            since = Some(it.next().cloned().unwrap_or_default());
        } else if let Some(given) = a.strip_prefix("--waiting-since=") {
            since = Some(given.to_string());
        } else if a == "--written-by" {
            writers.push(it.next().cloned().unwrap_or_default());
        } else if let Some(writer) = a.strip_prefix("--written-by=") {
            writers.push(writer.to_string());
        } else {
            extra.get_or_insert(a);
        }
    }
    let role = role.map(|r| r.trim().to_string()).filter(|r| !r.is_empty());
    let Some(role) = role else {
        let _ = writeln!(out, "--for needs a role: {}", roles.all_roles().join(", "));
        return 2;
    };
    if let Some(extra) = extra {
        let _ = writeln!(out, "--for takes only a role, not {extra}");
        return 2;
    }
    if let Some(given) = since {
        ask.waiting_since = match waiting_since(&given) {
            Ok(since) => Some(since),
            Err(wrong) => {
                let _ = writeln!(out, "{wrong}");
                return 2;
            }
        };
    }
    for given in writers {
        let Some(writer) = chosen::writer_of(&given) else {
            let said = crate::words::delegate::choice_writer_unknown(&given);
            let _ = writeln!(out, "{said}");
            return 2;
        };
        ask.written_by.push(writer);
    }
    let not_by = std::env::var(review_loop::NOT_BY_ENV).unwrap_or_default();
    ask.authors = not_by
        .split(',')
        .filter(|author| !author.trim().is_empty())
        .map(str::to_string)
        .collect();
    models_asked(&role, json, &roles, deps, &ask, out)
}
