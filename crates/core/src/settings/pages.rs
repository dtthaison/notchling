pub const PAGES: &[(&str, &[&str])] = &[
    (
        "general",
        &[
            "appearance",
            "checkForUpdates",
            "downloadUpdatesAutomatically",
            "showWhatsNew",
            "showInDock",
            "githubPollMinutes",
        ],
    ),
    (
        "notch",
        &[
            "hideNotch",
            "notchWidth",
            "showPet",
            "showLastReply",
            "replyFromNotch",
            "attentionLevel",
        ],
    ),
    ("chat", &["chatHistory", "keepFinishedSessions"]),
    (
        "search",
        &[
            "searchShortcut",
            "inboxShortcut",
            "searchIndexRange",
            "searchCategories",
            "searchCategoryOrder",
            "semanticSearch",
            "semanticPaused",
            "semanticModel",
        ],
    ),
    (
        "keep-awake",
        &[
            "mode",
            "active",
            "keepDisplayOn",
            "continueAfterSleep",
            "continueAfterNetworkLoss",
            "continueAfterRestart",
        ],
    ),
    (
        "claude-code",
        &["answerFromNotch", "keepPages", "claudeUseChrome"],
    ),
    ("codex", &["codexNetwork", "codexUseChrome"]),
    (
        "antigravity",
        &["antigravityChannel", "antigravityRemoteIn"],
    ),
    (
        "notchling-agent",
        &[
            "agentShareClaudeSkills",
            "agentDefaultEndpoint",
            "agentDefaultMode",
            "agentAutoReviewer",
            "agentIdleMinutes",
        ],
    ),
    (
        "delegation",
        &[
            "delegateCodex",
            "delegateAgy",
            "delegateClaude",
            "delegateAgent",
            "delegateClaudeAccounts",
            "delegateCodexAccounts",
            "delegateAgyAccounts",
            "diskMinFreeForWriteGb",
            "diskWarnFreeGb",
            "diskPauseFreeGb",
            "diskMaxBuildFolders",
            "cargoJobsAtOnce",
        ],
    ),
    (
        "limits",
        &[
            "limitMode",
            "limitSwitchAt",
            "codexLimitMode",
            "antigravityLimitMode",
        ],
    ),
    (
        "costs",
        &[
            "skillsAutoUpdate",
            "costPreset",
            "costPicks",
            "costClaude",
            "costCodex",
            "costAgy",
            "costGuard",
        ],
    ),
    ("permissions", &["clusterFailover", "bridgeEnabled"]),
];

pub const UNSHOWN: &[&str] = &[
    "askedAccessibility",
    "dismissed",
    "hiddenAgents",
    "accounts",
    "untrackedCostAccount",
    "antigravityAccounts",
    "claudeDesktopAccounts",
    "codexAccounts",
    "migratedFromAwake",
    "chatClosedSessions",
    "chatUsedSessions",
    "chatInspector",
    "codexPicks",
    "chatProjectFolders",
    "newSessionChoice",
    "chatOpen",
    "chatSelection",
    "chatWindowFrame",
    "chatPanels",
    "settingsSheet",
    "chatPageWidth",
    "costProfileApp",
    "vaultReminderSent",
    "debugAccessCertsFile",
    "whatsNewSeen",
];

pub fn page_of(key: &str) -> Option<&'static str> {
    PAGES
        .iter()
        .find(|(_, keys)| keys.contains(&key))
        .map(|(page, _)| *page)
}

#[cfg(test)]
#[path = "pages_tests.rs"]
mod tests;
