use super::{choice, key, KeySpec, D, K};

pub const KEYS: &[KeySpec] = &[
    choice("mode", "off", &["off", "on", "whileWorking"], true, "Keep Mac Awake: off, always on, or while an agent works")
        .free("Keep Mac awake", "Keep the Mac awake: off, on, or while agents work", "a preference of this Mac; it gives an agent nothing"),
    key("active", K::Bool, D::Bool(false), true, "Awake v1's on/off flag; read only when `mode` is unset, so the migration folds it into `mode`")
        .never("Keep awake (old)", "The first Awake version's on and off flag, folded into Keep Mac awake", "kept only for the migration"),
    key("keepDisplayOn", K::Bool, D::Bool(false), true, "Keep the display on too, not only the system")
        .free("Keep display on", "Keep the display on too while the Mac stays awake", "a display preference"),
    key("continueAfterSleep", K::Bool, D::Bool(true), true, "Resume background sessions after the Mac wakes (WakeResumer)")
        .ask("Continue agents after sleep", "When the Mac wakes, tell background agents whose reply sleep cut off to continue", "it types into sessions, so it changes what runs"),
    key("continueAfterNetworkLoss", K::Bool, D::Bool(true), false, "Resume background sessions once the network is back (NetworkResumer)")
        .ask("Continue agents after a network drop", "When the network is back, tell background agents whose reply it cut off to continue", "it types into sessions, so it changes what runs"),
    key("continueAfterRestart", K::Bool, D::Bool(true), false, "Resume the turns a restart of Notchling cut off (RestartTurns)")
        .ask("Continue agents after a restart", "When Notchling starts again, tell the agents whose turn it cut off to continue", "it types into sessions, so it changes what runs"),
    key("hideNotch", K::Bool, D::Bool(false), true, "Hide the notch (the menu's Show Notch is its inverse)")
        .free("Hide the notch", "Hide the agents in the notch (Settings shows it as Show agents in the notch)", "a display preference"),
    key("answerFromNotch", K::Bool, D::Bool(true), true, "Answer questions and permissions from the notch; first launch turns it on")
        .ask("Answer prompts from the notch", "Answer questions and permission prompts from the notch", "it changes where permission prompts are answered"),
    key("keepPages", K::Bool, D::Bool(true), true, "Keep local copies of published artifacts (the page hook)")
        .ask("Keep local copies of artifacts", "Keep a local copy of every page published with the Artifact tool", "it changes what Claude Code's hook does on every publish"),
    key("claudeUseChrome", K::Bool, D::Bool(false), false, "Start Claude Code sessions with Claude in Chrome turned on (`--chrome`); New Session's Use Chrome starts from it")
        .ask("Use Chrome", "Start new Claude Code sessions with Claude in Chrome turned on, so they can use your Chrome and its sign-ins", "it lets a session drive the user's real Chrome with their sign-ins"),
    key("showPet", K::Bool, D::Bool(true), true, "The animated pet in the notch")
        .free("Animate pet", "Show the animated pet in the notch", "a display preference"),
    key("replyFromNotch", K::Bool, D::Bool(true), true, "A reply box in the notch")
        .free("Reply from the notch", "Show a reply box for background agents in the notch", "a display preference"),
    key("showLastReply", K::Bool, D::Bool(true), true, "Show the last reply in the notch")
        .free("Show the last reply", "Show an agent's last reply when peeking at the notch", "a display preference"),
    key("askedAccessibility", K::Bool, D::Bool(false), true, "The Accessibility prompt was shown once (TabPerch)")
        .never("Accessibility asked", "The Accessibility prompt was shown once", "the app's own record"),
    choice("notchWidth", "medium", &["small", "medium", "large"], true, "Width of the notch's panel")
        .free("Notch width", "Width of the notch's panel: small, medium or large", "a display preference"),
    choice("attentionLevel", "normal", &["calm", "normal", "urgent"], false, "How hard Notchling tries to reach you when an agent is stopped")
        .free("Attention", "How hard Notchling tries to reach you when an agent is stopped: calm, normal or urgent", "a display preference"),
    key("dismissed", K::Dict, D::Empty, true, "Done rows cleared in the notch: agent id to time (seconds)")
        .never("Cleared notch rows", "Done rows cleared from the notch", "the app's own record"),
    key("hiddenAgents", K::Dict, D::Empty, true, "Agents hidden in the notch: agent id to the group they were hidden in")
        .never("Hidden notch agents", "Agents hidden in the notch", "an agent could hide its own row"),
];
