use crate::catalog::roles::ToolRoles;
use serde_json::{json, Value};

pub fn suffix(roles: &ToolRoles, model: &str) -> String {
    let mut text = String::new();
    let picks = roles.picks_of(model);
    for pick in &picks {
        text.push_str(&format!("  [{} at {}]", pick.roles.join(", "), pick.effort));
    }
    let not_for = roles.not_for(model);
    if !not_for.is_empty() {
        text.push_str(&format!("  [not for {}]", not_for.join(", ")));
    }
    if let Some(note) = picks
        .iter()
        .map(|p| p.note.as_str())
        .find(|n| !n.is_empty())
    {
        text.push_str(&format!("\n    use: {note}"));
    }
    text
}

pub fn effort_lines(roles: &ToolRoles) -> Vec<String> {
    roles
        .not_for_efforts()
        .into_iter()
        .map(|(matching, effort, roles)| {
            let of = matching.map(|m| format!("{m} at ")).unwrap_or_default();
            format!("  not for {}: {of}effort {effort}", roles.join(", "))
        })
        .collect()
}

pub fn json_fields(roles: &ToolRoles, model: &str, into: &mut Value) {
    let picks = roles.picks_of(model);
    if !picks.is_empty() {
        into["roles"] = picks
            .iter()
            .flat_map(|p| {
                p.roles
                    .iter()
                    .map(|r| json!({"role": r, "effort": p.effort}))
            })
            .collect();
        if let Some(note) = picks
            .iter()
            .map(|p| p.note.as_str())
            .find(|n| !n.is_empty())
        {
            into["use"] = note.into();
        }
    }
    let not_for = roles.not_for(model);
    if !not_for.is_empty() {
        into["notFor"] = not_for.into();
    }
}

pub fn efforts_json(roles: &ToolRoles) -> Value {
    roles
        .not_for_efforts()
        .into_iter()
        .map(|(matching, effort, roles)| {
            let mut v = json!({"effort": effort, "notFor": roles});
            if let Some(m) = matching {
                v["match"] = m.into();
            }
            v
        })
        .collect()
}
