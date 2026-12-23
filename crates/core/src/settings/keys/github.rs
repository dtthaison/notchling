use super::{key, KeySpec, D, K};

pub const KEYS: &[KeySpec] = &[
    key("githubPollMinutes", K::Int, D::Int(5), false, "Minutes between checks of GitHub for new and changed issues of followed projects (2 to 60)")
        .ranged(2, 60)
        .free("Check GitHub Every", "Minutes between checks of GitHub for new and changed issues of followed projects, 2 to 60", "a rate preference inside GitHub's own limits"),
];
