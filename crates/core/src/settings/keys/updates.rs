use super::{key, KeySpec, D, K};

pub const KEYS: &[KeySpec] = &[
    key("checkForUpdates", K::Bool, D::Bool(true), false, "Look for a newer Notchling release when the app starts and once a day; NOTCHLING_RELEASES=off turns it off whatever this says")
        .ask("Check for updates", "Look for a newer Notchling release when the app starts and once a day, and say so in the menu bar and in About", "it makes the app contact github.com on its own"),
    key("downloadUpdatesAutomatically", K::Bool, D::Bool(true), false, "Download a newer Notchling release as soon as a check finds it, so Update installs it in one click; installing always waits for the user")
        .ask("Download updates automatically", "Download a newer Notchling release in the background as soon as one is found, so Update installs it in one click", "it makes the app download releases on its own"),
    key("skillsAutoUpdate", K::Bool, D::Bool(true), false, "Keep Notchling’s installed skills and hook entries up to date when a new build starts")
        .ask("Keep Notchling's skills up to date", "Updates unchanged skills and hook entries when a new build starts and Install is on", "it lets Notchling write to agent configuration on its own"),
];
