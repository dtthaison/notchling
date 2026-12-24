use std::sync::OnceLock;

use notchling_engine::tools::folder::FolderCache;
use notchling_local_api::ApiError;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tools {
    Claude,
    Others,
    All,
}

pub(crate) fn asked_tools(args: &Value) -> Result<Tools, ApiError> {
    match args.get("tools") {
        None | Some(Value::Null) => Ok(Tools::Claude),
        Some(Value::String(tools)) if tools == "claude" => Ok(Tools::Claude),
        Some(Value::String(tools)) if tools == "others" => Ok(Tools::Others),
        Some(Value::String(tools)) if tools == "all" => Ok(Tools::All),
        Some(_) => Err(ApiError::bad_request(
            "sessions.list takes {\"tools\": \"all\" | \"others\" | \"claude\"}",
        )),
    }
}

pub(crate) fn with_delegated(args: &Value) -> Result<bool, ApiError> {
    match args.get("delegated") {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(delegated)) => Ok(*delegated),
        Some(_) => Err(ApiError::bad_request(
            "sessions.list takes {\"delegated\": true | false}",
        )),
    }
}

pub(crate) fn with_remote_kinds(args: &Value) -> Result<(bool, bool), ApiError> {
    let usage = "sessions.list takes {\"remote\": \"shell\" | \"codex\" | [\"shell\", \"codex\"]}";
    let kinds: Vec<&str> = match args.get("remote") {
        None | Some(Value::Null) => return Ok((false, false)),
        Some(Value::String(kind)) => vec![kind.as_str()],
        Some(Value::Array(list)) => list
            .iter()
            .map(|k| k.as_str().ok_or_else(|| ApiError::bad_request(usage)))
            .collect::<Result<_, _>>()?,
        Some(_) => return Err(ApiError::bad_request(usage)),
    };
    if kinds.iter().any(|k| *k != "shell" && *k != "codex") {
        return Err(ApiError::bad_request(usage));
    }
    Ok((kinds.contains(&"shell"), kinds.contains(&"codex")))
}

pub(crate) fn tagged(list: Value, tool: &str) -> Vec<Value> {
    let Value::Array(rows) = list else {
        return Vec::new();
    };
    rows.into_iter()
        .map(|mut row| {
            row["tool"] = Value::String(tool.to_string());
            row
        })
        .collect()
}

static FOLDERS: OnceLock<FolderCache> = OnceLock::new();

pub(crate) fn mark_folders_gone(list: Value) -> Value {
    mark_with(list, FOLDERS.get_or_init(FolderCache::default))
}

fn mark_with(mut list: Value, folders: &FolderCache) -> Value {
    let Value::Array(rows) = &mut list else {
        return list;
    };
    for row in rows {
        let Some(object) = row.as_object_mut() else {
            continue;
        };
        if object.get("node").is_some_and(|node| !node.is_null()) {
            continue;
        }
        let gone = object
            .get("cwd")
            .and_then(Value::as_str)
            .is_some_and(|cwd| folders.is_gone(cwd));
        if gone {
            object.insert("folderGone".into(), Value::Bool(true));
        }
    }
    list
}

#[cfg(test)]
mod folder_gone_tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_row_whose_folder_is_missing_gets_folder_gone_and_the_others_stay_as_they_were() {
        let dir = std::env::temp_dir().join(format!("nl-sessions-gone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let missing = dir.join("deleted");
        let rows = json!([
            {"id": "a", "cwd": missing.to_string_lossy()},
            {"id": "b", "cwd": dir.to_string_lossy()},
            {"id": "c", "cwd": ""},
            {"id": "d"},
            {"id": "e", "cwd": missing.to_string_lossy(), "node": {"id": "m2", "name": "m2", "online": true}},
        ]);
        let marked = mark_with(rows, &FolderCache::default());
        assert_eq!(marked[0]["folderGone"], json!(true));
        for i in 1..5 {
            assert!(marked[i].get("folderGone").is_none(), "row {i}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_list_that_is_not_an_array_is_returned_as_it_is() {
        let marked = mark_with(json!({"x": 1}), &FolderCache::default());
        assert_eq!(marked, json!({"x": 1}));
    }
}
