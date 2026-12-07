use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Session,
    Week,
    Other,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Session => "session",
            Kind::Week => "week",
            Kind::Other => "other",
        }
    }

    pub fn of_label(label: &str) -> Kind {
        match label {
            "5h" => Kind::Session,
            "Week" => Kind::Week,
            _ => Kind::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UsageWindow {
    pub percent: f64,
    pub resets_at: Option<f64>,
    pub projected: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub label: String,
    pub kind: Kind,
    pub percent: f64,
    pub resets_at: Option<f64>,
    pub projected: bool,
}

impl Bar {
    pub fn window(&self) -> UsageWindow {
        UsageWindow {
            percent: self.percent,
            resets_at: self.resets_at,
            projected: self.projected,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub name: Option<String>,
    pub bars: Vec<Bar>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UsageReport {
    pub groups: Vec<Group>,
    pub fetched: f64,
}

impl UsageReport {
    pub fn bars(&self) -> Vec<&Bar> {
        self.groups.iter().flat_map(|g| g.bars.iter()).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.groups.iter().all(|g| g.bars.is_empty())
    }

    pub fn to_json(&self) -> Value {
        json!({
            "fetched": self.fetched,
            "groups": self.groups.iter().map(|g| json!({
                "name": g.name,
                "bars": g.bars.iter().map(|b| {
                    let mut bar = json!({
                        "label": b.label,
                        "kind": b.kind.as_str(),
                        "percent": b.percent,
                        "resets_at": b.resets_at,
                    });
                    if b.projected {
                        bar["projected"] = json!(true);
                    }
                    bar
                }).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reached {
    Credits,
    Limit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credits {
    #[serde(default)]
    pub unlimited: bool,
    #[serde(default)]
    pub balance: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Standing {
    #[serde(default)]
    pub reached: Option<Reached>,
    #[serde(default)]
    pub credits: Option<Credits>,
}

impl Standing {
    pub fn is_empty(&self) -> bool {
        self.reached.is_none() && self.credits.is_none()
    }

    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GroupedUsage {
    pub groups: Vec<GroupedGroup>,
    pub fetched: f64,
    pub source: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GroupedGroup {
    pub name: String,
    pub bars: Vec<(String, UsageWindow)>,
}

impl UsageWindow {
    pub fn projected_at(self, now: f64) -> UsageWindow {
        match self.resets_at {
            Some(at) if at <= now => UsageWindow {
                percent: 0.0,
                resets_at: None,
                projected: true,
            },
            _ => self,
        }
    }
}

impl GroupedUsage {
    pub fn projected(&self, now: f64) -> Option<GroupedUsage> {
        let groups: Vec<GroupedGroup> = self
            .groups
            .iter()
            .map(|g| GroupedGroup {
                name: g.name.clone(),
                bars: g
                    .bars
                    .iter()
                    .map(|(label, w)| (label.clone(), w.projected_at(now)))
                    .collect(),
            })
            .filter(|g| !g.bars.is_empty())
            .collect();
        (!groups.is_empty()).then_some(GroupedUsage {
            groups,
            fetched: self.fetched,
            source: self.source.clone(),
        })
    }
}

impl From<&GroupedUsage> for UsageReport {
    fn from(usage: &GroupedUsage) -> UsageReport {
        UsageReport {
            groups: usage
                .groups
                .iter()
                .map(|g| Group {
                    name: Some(g.name.clone()),
                    bars: g
                        .bars
                        .iter()
                        .map(|(label, w)| Bar {
                            label: label.clone(),
                            kind: Kind::of_label(label),
                            percent: w.percent,
                            resets_at: w.resets_at,
                            projected: w.projected,
                        })
                        .collect(),
                })
                .collect(),
            fetched: usage.fetched,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RESET: f64 = 1_800_000_000.0;

    fn window(percent: f64) -> UsageWindow {
        UsageWindow {
            projected: false,
            percent,
            resets_at: Some(RESET),
        }
    }

    #[test]
    fn grouped_usage_keeps_groups_and_classifies_bars_by_label() {
        let grouped = GroupedUsage {
            groups: vec![
                GroupedGroup {
                    name: "Codex".into(),
                    bars: vec![("5h".into(), window(25.0)), ("Week".into(), window(25.0))],
                },
                GroupedGroup {
                    name: "Code Review".into(),
                    bars: vec![
                        ("Month".into(), window(25.0)),
                        ("3h".into(), window(25.0)),
                        ("Limit".into(), window(25.0)),
                    ],
                },
            ],
            fetched: 7.0,
            source: None,
        };
        let report = UsageReport::from(&grouped);
        let names: Vec<_> = report.groups.iter().map(|g| g.name.clone()).collect();
        assert_eq!(
            names,
            vec![Some("Codex".to_string()), Some("Code Review".to_string())]
        );
        let kinds = |i: usize| {
            report.groups[i]
                .bars
                .iter()
                .map(|b| b.kind)
                .collect::<Vec<_>>()
        };
        assert_eq!(kinds(0), vec![Kind::Session, Kind::Week]);
        assert_eq!(kinds(1), vec![Kind::Other; 3]);
        let labels: Vec<_> = report.groups[1]
            .bars
            .iter()
            .map(|b| b.label.as_str())
            .collect();
        assert_eq!(labels, vec!["Month", "3h", "Limit"]);
        assert_eq!(report.bars()[0].window(), window(25.0));
        assert_eq!(report.fetched, 7.0);
        assert!(!report.is_empty());
    }

    #[test]
    fn an_empty_report_is_empty_and_json_names_the_kinds() {
        let empty = UsageReport {
            groups: vec![Group {
                name: None,
                bars: vec![],
            }],
            fetched: 0.0,
        };
        assert!(empty.is_empty());
        let one = UsageReport::from(&GroupedUsage {
            groups: vec![GroupedGroup {
                name: "G".into(),
                bars: vec![("Week".into(), window(9.0))],
            }],
            fetched: 1.0,
            source: None,
        });
        let json = one.to_json();
        assert_eq!(json["groups"][0]["bars"][0]["kind"], "week");
        assert_eq!(json["groups"][0]["bars"][0]["percent"], 9.0);
        assert_eq!(json["groups"][0]["name"], "G");
    }
}
