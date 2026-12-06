#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergedPull {
    pub number: u64,
    pub created: u64,
    pub merged: u64,
    pub closes: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub id: u64,
    pub workflow: String,
    pub sha: String,
    pub branch: String,
    pub event: String,
    pub conclusion: Option<String>,
    pub attempt: u32,
    pub created: u64,
    pub started: u64,
    pub updated: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetched<T> {
    pub value: T,
    pub truncated: bool,
}
