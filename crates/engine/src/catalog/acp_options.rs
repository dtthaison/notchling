use super::LiveModel;
use crate::tools::acp::ConfigOption;

pub const MODEL_ID: &str = "model";

pub const EFFORT_IDS: [&str; 2] = ["thought_level", "effort"];

pub fn live_models(options: &[ConfigOption], before: &[LiveModel]) -> Option<Vec<LiveModel>> {
    let model = options.iter().find(|o| o.id == MODEL_ID)?;
    if model.values.is_empty() {
        return None;
    }
    let level = options.iter().find(|o| EFFORT_IDS.contains(&o.id.as_str()));
    let efforts: Vec<String> = level
        .map(|o| o.values.iter().map(|v| v.value.clone()).collect())
        .unwrap_or_default();
    let default_effort = level.map(|o| o.current.clone()).filter(|c| !c.is_empty());
    let models = model
        .values
        .iter()
        .map(|v| {
            let known = before
                .iter()
                .find(|b| b.id == v.value)
                .filter(|b| !b.efforts.is_empty() && efforts.iter().all(|e| b.efforts.contains(e)));
            LiveModel {
                id: v.value.clone(),
                name: Some(v.name.clone()),
                efforts: known.map_or_else(|| efforts.clone(), |b| b.efforts.clone()),
                default_effort: default_effort.clone(),
                ..LiveModel::default()
            }
        })
        .collect();
    Some(models)
}

fn widened(known: &[String], seen: &[String]) -> Vec<String> {
    if seen.iter().all(|e| known.contains(e)) {
        return known.to_vec();
    }
    let mut out = seen.to_vec();
    out.extend(known.iter().filter(|e| !seen.contains(e)).cloned());
    out
}

pub fn merged(options: &[ConfigOption], before: &[LiveModel]) -> Option<Vec<LiveModel>> {
    let model = options.iter().find(|o| o.id == MODEL_ID)?;
    if model.values.is_empty() {
        return None;
    }
    let level = options.iter().find(|o| EFFORT_IDS.contains(&o.id.as_str()));
    let efforts: Vec<String> = level
        .map(|o| o.values.iter().map(|v| v.value.clone()).collect())
        .unwrap_or_default();
    let current_effort = level.map(|o| o.current.clone()).filter(|c| !c.is_empty());
    let mut out = before.to_vec();
    for v in &model.values {
        let at = match out.iter().position(|m| m.id == v.value) {
            Some(at) => at,
            None => {
                out.push(LiveModel {
                    id: v.value.clone(),
                    ..LiveModel::default()
                });
                out.len() - 1
            }
        };
        let slot = &mut out[at];
        slot.name = Some(v.name.clone());
        slot.efforts = widened(&slot.efforts, &efforts);
        if slot.default_effort.is_none() && v.value == model.current {
            slot.default_effort = current_effort.clone();
        }
    }
    Some(out)
}
