use super::*;

pub fn wants_for(args: &[String]) -> bool {
    args.iter().any(|a| a == "--for" || a.starts_with("--for="))
}

pub fn run_for(args: &[String], json: bool, deps: &Deps, out: &mut dyn Write) -> i32 {
    let roles = Roles::load(deps.catalog_file.as_deref());
    let mut role: Option<String> = None;
    let mut json = json;
    let mut extra: Option<&String> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--for" {
            role = Some(it.next().cloned().unwrap_or_default());
        } else if let Some(r) = a.strip_prefix("--for=") {
            role = Some(r.to_string());
        } else if a == "--json" {
            json = true;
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
    let not_by = std::env::var(review_loop::NOT_BY_ENV).unwrap_or_default();
    let authors: Vec<String> = not_by
        .split(',')
        .filter(|author| !author.trim().is_empty())
        .map(str::to_string)
        .collect();
    models_for(&role, json, &roles, deps, &authors, out)
}
