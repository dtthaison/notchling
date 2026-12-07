use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigValue {
    pub value: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigOption {
    pub id: String,
    pub name: String,
    pub current: String,
    pub values: Vec<ConfigValue>,
}

impl ConfigOption {
    pub fn parse(list: Option<&Value>) -> Vec<ConfigOption> {
        let Some(list) = list.and_then(Value::as_array) else {
            return Vec::new();
        };
        list.iter()
            .filter_map(|o| {
                let id = o.get("id")?.as_str()?;
                if o.get("type").and_then(Value::as_str) != Some("select") {
                    return None;
                }
                let values = o
                    .get("options")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or(&[])
                    .iter()
                    .filter_map(|v| {
                        let value = v.get("value")?.as_str()?;
                        Some(ConfigValue {
                            value: value.to_string(),
                            name: v
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or(value)
                                .into(),
                        })
                    })
                    .collect();
                Some(ConfigOption {
                    id: id.to_string(),
                    name: o.get("name").and_then(Value::as_str).unwrap_or(id).into(),
                    current: o
                        .get("currentValue")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .into(),
                    values,
                })
            })
            .collect()
    }

    pub fn current_name(&self) -> &str {
        self.values
            .iter()
            .find(|v| v.value == self.current)
            .map_or(self.current.as_str(), |v| v.name.as_str())
    }

    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id, "name": self.name, "current": self.current,
            "values": self.values.iter().map(|v| json!({"value": v.value, "name": v.name})).collect::<Vec<_>>(),
        })
    }
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
