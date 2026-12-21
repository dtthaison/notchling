use serde::Serialize;

use super::marks::{Mark, MarkKind};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Machine {
    pub id: String,
    pub online: bool,
    pub publisher: bool,
    pub worker: bool,
    pub tools: Vec<String>,
    pub running: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Placement {
    pub kind: MarkKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
}

pub fn needs_flutter<'a>(paths: impl IntoIterator<Item = &'a str>) -> bool {
    paths
        .into_iter()
        .any(|path| path == "apps/flutter" || path.starts_with("apps/flutter/"))
}

pub fn place(
    kind: MarkKind,
    marks: &[Mark],
    machines: &[Machine],
    tools: &[&str],
    size: Option<&str>,
) -> Placement {
    let mut choice = Placement {
        kind,
        node: None,
        reason: Some("no_machine"),
    };
    if size.is_some_and(|size| size != "S") {
        choice.reason = Some("too_big");
        return choice;
    }
    choice.node = machines
        .iter()
        .filter(|node| {
            node.online
                && tools
                    .iter()
                    .all(|tool| node.tools.iter().any(|t| t == tool))
        })
        .filter(|node| match kind {
            MarkKind::Checks => node.worker && !node.publisher,
            MarkKind::Publish => node.publisher,
            MarkKind::Model => true,
        })
        .filter(|node| {
            marks.iter().any(|mark| {
                mark.node == node.id && mark.kind == kind && node.running < mark.at_once
            })
        })
        .min_by_key(|node| (node.running, &node.id))
        .map(|node| node.id.clone());
    if choice.node.is_some() {
        choice.reason = None;
    }
    choice
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_needs_a_mark_tools_space_and_an_online_non_publisher_worker() {
        let node = |id: &str, online, publisher, running, tools: &[&str]| Machine {
            id: id.into(),
            online,
            publisher,
            worker: true,
            running,
            tools: tools.iter().map(|t| t.to_string()).collect(),
        };
        let mut nodes = vec![
            node("publisher", true, true, 0, &["runner", "flutter"]),
            node("full", true, false, 1, &["runner", "flutter"]),
            node("offline", false, false, 0, &["runner", "flutter"]),
            node("no-flutter", true, false, 0, &["runner"]),
            node("unmarked", true, false, 0, &["runner", "flutter"]),
        ];
        let marks: Vec<_> = nodes
            .iter()
            .take(4)
            .map(|n| Mark {
                node: n.id.clone(),
                kind: MarkKind::Checks,
                at_once: 1,
            })
            .collect();
        let place_for = |nodes: &[Machine], size| {
            place(
                MarkKind::Checks,
                &marks,
                nodes,
                &["runner", "flutter"],
                Some(size),
            )
        };
        assert_eq!(place_for(&nodes, "S").reason, Some("no_machine"));
        nodes[2].online = true;
        assert_eq!(place_for(&nodes, "S").node.as_deref(), Some("offline"));
        assert_eq!(place_for(&nodes, "M").reason, Some("too_big"));
        assert!(needs_flutter(["apps/flutter/lib/a.dart"]));
        assert!(!needs_flutter(["apps/flutterish/a"]));
    }
}
