use serde_json::{json, Value};

use super::model::{DeliveryModel, Health, Numbers, Saved, Train, T0, T2};
use crate::views::ViewSpec;

pub const VIEWS: [ViewSpec; 4] = [
    ViewSpec {
        name: "settings-delivery",
        size: (620.0, 1900.0),
        about: "the Settings sheet's Delivery page for a project with a rules file: tiers, size caps, the merge train, runners, a change with its preview and the numbers (made-up data)",
    },
    ViewSpec {
        name: "settings-delivery-adopt",
        size: (620.0, 1500.0),
        about: "the Delivery page for a project with no rules file: the defaults and Adopt Delivery (made-up data)",
    },
    ViewSpec {
        name: "settings-delivery-opened",
        size: (620.0, 1900.0),
        about: "the Delivery page after Propose Change opened a pull request (made-up data)",
    },
    ViewSpec {
        name: "settings-delivery-refused",
        size: (620.0, 1900.0),
        about: "the Delivery page with a number that is not a whole number and a change the daemon refused (made-up data)",
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Rules,
    Adopt,
    Opened,
    Refused,
}

pub fn shown(name: &str) -> Option<Shown> {
    Some(match name {
        "settings-delivery" => Shown::Rules,
        "settings-delivery-adopt" => Shown::Adopt,
        "settings-delivery-opened" => Shown::Opened,
        "settings-delivery-refused" => Shown::Refused,
        _ => return None,
    })
}

fn config() -> Value {
    json!({
        "tiers": {"t0": ["docs/**", "changes/*.md"], "t0NewOnly": ["fixtures/**"], "t2": ["**/Cargo.toml", ".github/**"]},
        "size": {"t0Lines": 300, "t1Lines": 400, "t1Files": 20, "t1Commits": 3},
        "phase": 1,
        "train": {"batch": 2, "maxBatch": 4},
        "reviewerApp": "notchling-review[bot]",
        "runners": {"linux": ["github"], "windows": ["github"], "macos": ["self-hosted", "macos"], "maxJobs": 2},
    })
}

fn base(state: &str) -> DeliveryModel {
    let mut model = DeliveryModel::default();
    model.set_projects(&json!({"projects": [
        {"name": "Notchling", "repo": "octo/notchling"},
        {"name": "Hello", "repo": "octo/hello"},
    ]}));
    model.choose("octo/hello");
    let id = model.load_id();
    model.finish(id, Ok(json!({"state": state, "config": config()})));
    model
}

fn edited(mut model: DeliveryModel) -> DeliveryModel {
    model.add_path(T0, "scripts/**");
    model.remove_path(T2, ".github/**");
    model.set_number("size.t1Lines", "250");
    model.set_hosted("linux", false, &[]);
    model
}

fn healthy(mut model: DeliveryModel) -> DeliveryModel {
    model.health = Health::Ready(Numbers {
        at: 1_790_000_000,
        days: 30,
        merged: 42,
        main_red: 1,
        flake_rate: Some(0.04),
        follow_up_rate: None,
        complete: false,
    });
    model.train = Some(Train {
        on: true,
        landed: 17,
        held: 1,
        ejected: 2,
    });
    model
}

fn preview(model: &mut DeliveryModel) {
    if let Some(job) = model.begin_preview() {
        let lines: Vec<Value> = [
            (
                "tiers.t0",
                json!(["docs/**", "changes/*.md"]),
                json!(["docs/**", "changes/*.md", "scripts/**"]),
            ),
            (
                "tiers.t2",
                json!(["**/Cargo.toml", ".github/**"]),
                json!(["**/Cargo.toml"]),
            ),
            ("size.t1Lines", json!(400), json!(250)),
            (
                "runners.linux",
                json!(["github"]),
                json!(["self-hosted", "linux"]),
            ),
        ]
        .into_iter()
        .map(|(key, from, to)| json!({"key": key, "from": from, "to": to}))
        .collect();
        model.finish_preview(job.id, Ok(json!({"changes": lines})));
    }
}

pub fn model(which: Shown) -> DeliveryModel {
    match which {
        Shown::Rules => {
            let mut model = edited(healthy(base("valid")));
            preview(&mut model);
            model
        }
        Shown::Adopt => {
            let mut model = base("missing");
            model.add_path("approvers", "octocat");
            model.train = Some(Train::default());
            model
        }
        Shown::Opened => {
            let mut model = healthy(edited(base("valid")));
            let id = model.begin_propose(false).map_or(0, |job| job.id);
            model.landed(
                id,
                Ok(json!({"pull": {"number": 214, "url": "https://github.com/octo/hello/pull/214"}})),
            );
            model
        }
        Shown::Refused => {
            let mut model = healthy(base("valid"));
            model.set_number("train.batch", "9");
            if let Some(job) = model.begin_preview() {
                model.finish_preview(
                    job.id,
                    Err("train.batch must be at most train.maxBatch (4)".into()),
                );
            }
            model.set_number("size.t1Files", "many");
            model.saved = Saved::Failed("The bot's key was not released.".into());
            model
        }
    }
}
