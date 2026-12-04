use crate::catalog::DEFAULT_CONTEXT;
use crate::provider::ToolSpec;
use crate::tools::Registry;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolProfile {
    Full,
    Small,
}

const SMALL: &[(&str, &str)] = &[
    (
        "Read",
        "Read numbered lines or list a folder. Offset starts at 1.",
    ),
    ("Edit", "Replace matching text. Read the file first."),
    ("Bash", "Run a shell command."),
    ("Glob", "Find paths matching a glob."),
];

impl ToolProfile {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "full" => Some(Self::Full),
            "small" => Some(Self::Small),
            _ => None,
        }
    }

    pub fn for_window(context: Option<u64>) -> Self {
        match context {
            Some(1..=DEFAULT_CONTEXT) => Self::Small,
            _ => Self::Full,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Full => "full",
        }
    }

    pub(crate) fn allows(self, registry: &Registry, name: &str) -> bool {
        self == Self::Full
            || SMALL
                .iter()
                .any(|(tool, _)| tool.eq_ignore_ascii_case(name))
            || (registry.source_in_small() && name.starts_with("mcp__"))
    }

    pub(crate) fn specs(self, registry: &Registry) -> Vec<ToolSpec> {
        let specs = registry.specs();
        if self == Self::Full {
            return specs;
        }
        let mut small: Vec<ToolSpec> = SMALL
            .iter()
            .filter_map(|(name, description)| {
                let mut spec = specs.iter().find(|spec| spec.name == *name)?.clone();
                spec.description = (*description).into();
                if let Some(properties) = spec.parameters["properties"].as_object_mut() {
                    for field in properties
                        .values_mut()
                        .filter_map(|value| value.as_object_mut())
                    {
                        field.remove("description");
                    }
                }
                Some(spec)
            })
            .collect();
        if registry.source_in_small() {
            small.extend(registry.source_specs());
        }
        small
    }
}
