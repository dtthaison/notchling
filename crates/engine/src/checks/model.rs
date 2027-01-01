use serde::{Deserialize, Serialize};

pub const DETECTOR_VERSION: u32 = 3;
pub const EVIDENCE_TEXT_MAX: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stack {
    Rust,
    TypeScript,
    Python,
    Go,
    Dart,
    Swift,
    C,
}

impl Stack {
    pub const ALL: [Stack; 7] = [
        Stack::Rust,
        Stack::TypeScript,
        Stack::Python,
        Stack::Go,
        Stack::Dart,
        Stack::Swift,
        Stack::C,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Stack::Rust => "rust",
            Stack::TypeScript => "typescript",
            Stack::Python => "python",
            Stack::Go => "go",
            Stack::Dart => "dart",
            Stack::Swift => "swift",
            Stack::C => "c",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Layer {
    #[serde(rename = "L1-shape")]
    Shape,
    #[serde(rename = "L2-static")]
    Static,
    #[serde(rename = "L3-tests")]
    Tests,
    #[serde(rename = "L4-formal")]
    Formal,
    #[serde(rename = "L5-runtime")]
    Runtime,
    #[serde(rename = "L6-loop")]
    Loop,
    #[serde(rename = "L7-judgment")]
    Judgment,
}

impl Layer {
    pub const ALL: [Layer; 7] = [
        Layer::Shape,
        Layer::Static,
        Layer::Tests,
        Layer::Formal,
        Layer::Runtime,
        Layer::Loop,
        Layer::Judgment,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Layer::Shape => "L1-shape",
            Layer::Static => "L2-static",
            Layer::Tests => "L3-tests",
            Layer::Formal => "L4-formal",
            Layer::Runtime => "L5-runtime",
            Layer::Loop => "L6-loop",
            Layer::Judgment => "L7-judgment",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemState {
    #[serde(rename = "present")]
    Present,
    #[serde(rename = "partial")]
    Partial,
    #[serde(rename = "missing")]
    Missing,
    #[serde(rename = "n.a.")]
    NotApplicable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LayerState {
    None,
    Partial,
    Good,
    Optional,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Evidence {
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemCard {
    pub item: String,
    pub core: bool,
    pub state: ItemState,
    #[serde(default)]
    pub evidence: Vec<Evidence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packages_with: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packages_of: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsure: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayerCard {
    pub id: Layer,
    pub state: LayerState,
    pub items: Vec<ItemCard>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageItem {
    pub item: String,
    pub state: ItemState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageCard {
    pub path: String,
    pub stack: Stack,
    pub items: Vec<PackageItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Summary {
    pub good: u32,
    pub partial: u32,
    pub of: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileKind {
    pub kind: String,
    pub files: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scorecard {
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scanned_at: Option<String>,
    pub detector_version: u32,
    pub stacks: Vec<Stack>,
    pub packages: Vec<PackageCard>,
    pub layers: Vec<LayerCard>,
    pub summary: Summary,
    pub gate_ready: bool,
    #[serde(default)]
    pub files_cut: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seen: Vec<FileKind>,
}
