use super::{key, KeySpec, D, K};

pub const KEYS: &[KeySpec] = &[
    key("diskMinFreeForWriteGb", K::Int, D::Int(40), false, "Free space in GB a delegated job that may edit files needs on its folder's disk to start (1 to 1000); under it notchling delegate --write refuses with busy")
        .ranged(1, 1000)
        .ask("Free Space to Start Builders", "Free space in GB a delegated job that may edit files needs on its folder's disk before it starts, 1 to 1000", "a lower value lets agents start builds that can fill the disk"),
    key("diskWarnFreeGb", K::Int, D::Int(30), false, "Free space in GB on the data disk under which the Inbox warns (1 to 1000); the warning clears above it")
        .ranged(1, 1000)
        .free("Warn When Free Space Is Under", "Free space in GB on the data disk under which the Inbox warns, 1 to 1000", "a notification preference"),
    key("diskPauseFreeGb", K::Int, D::Int(10), false, "Free space in GB on the data disk under which running delegated jobs that may edit files are paused (1 to 1000); they resume above the start threshold or when you press Resume in the Inbox")
        .ranged(1, 1000)
        .ask("Pause Jobs When Free Space Is Under", "Free space in GB on the data disk under which running jobs that may edit files are paused, 1 to 1000", "a lower value lets jobs fill the disk before they pause"),
    key("diskMaxBuildFolders", K::Int, D::Int(5), false, "How many build folders of delegated jobs may exist at once (1 to 50); a new builder first cleans the oldest folder whose worktree is gone or merged, and waits when there is none")
        .ranged(1, 50)
        .ask("Build Folders at Once", "How many build folders of delegated jobs may exist at once, 1 to 50; a new builder waits when all are in use", "a higher value lets builders fill the disk with build folders"),
    key("cargoJobsAtOnce", K::Int, D::Int(1), false, "How many check runs with a cargo step run at once on this Mac, across all projects and worktrees (1 to 4); the rest wait in line")
        .ranged(1, 4)
        .free("Cargo Jobs at Once", "How many check runs with a cargo step run at once on this Mac, 1 to 4; the rest wait in line", "a pace preference for this Mac's own builds"),
];
