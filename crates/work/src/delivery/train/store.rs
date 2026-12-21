use super::machine::State;
use notchling_engine::store;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const DOC: &str = "daemon/delivery-train";
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Doc {
    version: u32,
    projects: BTreeMap<String, State>,
}

fn parse(text: &str) -> Result<BTreeMap<String, State>, String> {
    let doc: Doc = serde_json::from_str(text)
        .map_err(|e| format!("the train's kept state can't be read: {e}"))?;
    if doc.version != VERSION {
        return Err(format!(
            "the train's kept state is version {}, this Notchling reads {VERSION}",
            doc.version
        ));
    }
    Ok(doc.projects)
}

fn read(text: Option<&str>) -> Result<BTreeMap<String, State>, String> {
    match text {
        Some(text) => parse(text),
        None => Ok(BTreeMap::new()),
    }
}

pub fn modify(
    data_dir: &Path,
    project: &str,
    change: impl FnOnce(Option<State>) -> Result<State, String>,
) -> Result<State, String> {
    let mut made: Option<State> = None;
    store::update_doc(data_dir, DOC, |old| {
        let mut projects = read(old.as_deref())?;
        let state = change(projects.remove(project))?;
        projects.insert(project.to_string(), state.clone());
        made = Some(state);
        let doc = Doc {
            version: VERSION,
            projects,
        };
        serde_json::to_string(&doc)
            .map(Some)
            .map_err(|e| e.to_string())
    })?;
    made.ok_or_else(|| "nothing was kept".to_string())
}

pub fn save(data_dir: &Path, project: &str, state: &State) -> Result<(), String> {
    modify(data_dir, project, |_| Ok(state.clone())).map(|_| ())
}

pub fn load(data_dir: &Path, project: &str) -> Result<Option<State>, String> {
    let text = store::doc(data_dir, DOC)?;
    Ok(read(text.as_deref())?.remove(project))
}

pub fn all(data_dir: &Path) -> Result<BTreeMap<String, State>, String> {
    let text = store::doc(data_dir, DOC)?;
    read(text.as_deref())
}
