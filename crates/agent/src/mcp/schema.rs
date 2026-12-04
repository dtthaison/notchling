use serde_json::{json, Map, Value};

const KEEP: &[&str] = &[
    "type",
    "properties",
    "required",
    "items",
    "enum",
    "const",
    "description",
    "format",
    "minimum",
    "maximum",
    "exclusiveMinimum",
    "exclusiveMaximum",
    "minLength",
    "maxLength",
    "pattern",
    "minItems",
    "maxItems",
    "uniqueItems",
    "additionalProperties",
    "anyOf",
    "oneOf",
    "allOf",
    "$ref",
    "$defs",
    "definitions",
    "default",
    "title",
];

const NESTED: &[&str] = &["properties", "$defs", "definitions"];
const LISTS: &[&str] = &["anyOf", "oneOf", "allOf"];
const DEPTH: usize = 24;

pub fn parameters(schema: &Value) -> Value {
    let mut clean = clean(schema, 0);
    let Some(object) = clean.as_object_mut() else {
        return json!({"type": "object", "properties": {}});
    };
    object.insert("type".into(), json!("object"));
    if !object.get("properties").is_some_and(Value::is_object) {
        object.insert("properties".into(), json!({}));
    }
    if object.get("required").is_some_and(|r| !r.is_array()) {
        object.remove("required");
    }
    clean
}

fn clean(value: &Value, depth: usize) -> Value {
    let Some(object) = value.as_object() else {
        return value.clone();
    };
    if depth > DEPTH {
        return json!({});
    }
    let mut out = Map::new();
    for (key, inner) in object {
        if !KEEP.contains(&key.as_str()) {
            continue;
        }
        let cleaned = if NESTED.contains(&key.as_str()) {
            match inner.as_object() {
                Some(map) => Value::Object(
                    map.iter()
                        .map(|(k, v)| (k.clone(), clean(v, depth + 1)))
                        .collect(),
                ),
                None => continue,
            }
        } else if LISTS.contains(&key.as_str()) {
            match inner.as_array() {
                Some(list) => Value::Array(list.iter().map(|v| clean(v, depth + 1)).collect()),
                None => continue,
            }
        } else if key == "items" || key == "additionalProperties" {
            if inner.is_object() {
                clean(inner, depth + 1)
            } else {
                inner.clone()
            }
        } else {
            inner.clone()
        };
        out.insert(key.clone(), cleaned);
    }
    Value::Object(out)
}
