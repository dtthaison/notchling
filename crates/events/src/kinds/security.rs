use super::choices::{CallerTier, SwitchName};
use crate::field::{Count, Exe, Listing, Millis, Op, Version};
use crate::field_ref::{Machine, Ref};
use crate::spec::{AgentsRead, Durability, Group, Level, Lock, Proc};

log_choice! {
    pub enum RefusedWhy {
        Forbidden = "forbidden",
        PeerChanged = "peer_changed",
        NeedsApproval = "needs_approval",
        SwitchOff = "switch_off",
        NotDescendant = "not_descendant",
        AuditUnwritable = "audit_unwritable",
    }
}

log_choice! {
    pub enum PeerWhy {
        PeerUnknown = "peer_unknown",
        OtherUser = "other_user",
    }
}

log_choice! {
    pub enum LinkWith {
        Phone = "phone",
        Machine = "machine",
    }
}

log_choice! {
    pub enum UnservedWhy {
        SlotsFull = "slots_full",
        KeptForApp = "kept_for_app",
        NoThread = "no_thread",
        NoDescriptor = "no_descriptor",
        SocketError = "socket_error",
        Failed = "failed",
    }
}

log_choice! {
    pub enum SwitchCause {
        User = "user",
        RestoredAtLaunch = "restored_at_launch",
        DaemonStart = "daemon_start",
        FileSaidOnIgnored = "file_said_on_ignored",
        RestoreFailed = "restore_failed",
        ClusterJoin = "cluster_join",
        ClusterRejoin = "cluster_rejoin",
        ClusterNode = "cluster_node",
        AgentRequest = "agent_request",
    }
}

log_choice! {
    pub enum ClusterStep {
        Refused = "refused",
        Listen = "listen",
        Wiped = "wiped",
        Save = "save",
        SteppedDown = "stepped_down",
        Call = "call",
        Rejoined = "rejoined",
        Invited = "invited",
        InviteJoined = "invite_joined",
    }
}

log_choice! {
    pub enum DataRoot {
        Real = "real",
        Fixture = "fixture",
    }
}

log_choice! {
    pub enum StartAfter {
        CleanStop = "clean_stop",
        Unknown = "unknown",
    }
}

log_choice! {
    pub enum Sealing {
        Sealed = "sealed",
        Unsealed = "unsealed",
        Waiting = "waiting",
    }
}

log_choice! {
    pub enum StopCause {
        Quit = "quit",
        Signal = "signal",
        Replaced = "replaced",
        Update = "update",
        ServedNobody = "served_nobody",
    }
}

log_choice! {
    pub enum DetachCause {
        Quit = "quit",
        Dropped = "dropped",
    }
}

kinds! {
    group: Group::Security,
    ApiRefused = "api.refused", kv 1 {
        title: "Refused Requests",
        records: "A program asked the daemon for something it may not do, and was refused.",
        why: "Shows which program tried what and why it was stopped. An agent that keeps trying shows up here.",
        default: On,
        lock: Lock::Always("Every refusal is part of the audit trail."),
        sinks: AUDIT | ACTIVITY | DIAG,
        durability: Durability::Push,
        level: Level::Warn,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::No,
        keep_days: 0,
        fields {
            op: Op,
            exe: Option<Exe>,
            tier: CallerTier,
            why: RefusedWhy,
            switch: Option<SwitchName>,
        }
    }
    ApiUnknownPeer = "api.unknown_peer", kv 1 {
        title: "Unknown Programs",
        records: "A connection the daemon could not identify, or one that came from another user.",
        why: "Shows a program that is not one of Notchling's own trying to reach the daemon.",
        default: On,
        lock: Lock::Always("An unidentified caller is part of the audit trail."),
        sinks: AUDIT | ACTIVITY | DIAG,
        durability: Durability::Push,
        level: Level::Warn,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::No,
        keep_days: 0,
        fields {
            why: PeerWhy,
            exe: Option<Exe>,
        }
    }
    ApiUnserved = "api.unserved", kv 1 {
        title: "Connections Not Served",
        records: "The daemon closed connections without answering them: why, how many since the last such entry, the system's error number, and the connections open against the limit.",
        why: "Shows when Notchling could not answer its own app and commands, and what it ran out of.",
        default: On,
        lock: Lock::Always("A daemon that turns its clients away is part of the audit trail."),
        sinks: AUDIT | ACTIVITY | DIAG,
        durability: Durability::Push,
        level: Level::Warn,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::No,
        keep_days: 0,
        fields {
            why: UnservedWhy,
            closed: Count,
            os_error: Option<Count>,
            open: Count,
            limit: Count,
        }
    }
    ApiDescriptorLost = "api.descriptor_lost", kv 1 {
        title: "Connections Lost by the System",
        records: "A connection's descriptor stopped working under the daemon: its number, the system's error number, how many are open, which low numbers are free, and the names of the daemon's threads.",
        why: "Shows what the daemon was doing when the system took a connection away, so the cause can be found.",
        default: On,
        lock: Lock::Always("A daemon that loses its connections is part of the audit trail."),
        sinks: AUDIT | ACTIVITY | DIAG,
        durability: Durability::Push,
        level: Level::Warn,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::No,
        keep_days: 0,
        fields {
            descriptor: Count,
            os_error: Option<Count>,
            still_ours: bool,
            open: Option<Count>,
            free: Listing,
            threads: Listing,
        }
    }
    LinkBroken = "link.broken", kv 1 {
        title: "Phone and Machine Links Broken",
        records: "The system broke connections to phones or to other machines: which of the two, how many since the last such entry, and the system's error number.",
        why: "Shows when a phone or a machine lost its link through a fault on this Mac, not because it left.",
        default: On,
        lock: Lock::Always("A daemon that loses its connections is part of the audit trail."),
        sinks: AUDIT | ACTIVITY | DIAG,
        durability: Durability::Push,
        level: Level::Warn,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::No,
        keep_days: 0,
        fields {
            with: LinkWith,
            count: Count,
            os_error: Option<Count>,
        }
    }
    SwitchChanged = "switch.changed", kv 1 {
        title: "Switches On and Off",
        records: "One of the daemon's switches went on or off, and what caused it.",
        why: "A switch decides what Notchling may do on your Mac. This shows who turned each one on or off, and when.",
        default: On,
        lock: Lock::Always("Switches decide what agents may do, so every change is recorded."),
        sinks: AUDIT | ACTIVITY | DIAG,
        durability: Durability::Push,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::No,
        keep_days: 0,
        fields {
            switch: SwitchName,
            on: bool,
            cause: SwitchCause,
        }
    }
    DaemonStarted = "daemon.started", kv 1 {
        title: "Daemon Started",
        records: "The daemon started: its version, the macOS version, whether it runs over real folders, and whether the Audit was sealed.",
        why: "Shows each restart and whether the one before it was a clean stop.",
        default: On,
        lock: Lock::Always("A restart can hide a gap, so every start is recorded."),
        sinks: AUDIT | ACTIVITY | DIAG,
        durability: Durability::Push,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::No,
        keep_days: 0,
        fields {
            daemon: Version,
            macos: Version,
            data_root: DataRoot,
            after: StartAfter,
            sealing: Sealing,
        }
    }
    DaemonReplaced = "daemon.replaced", kv 1 {
        title: "Leftover Daemon Replaced",
        records: "The app stopped a daemon left over from a deleted copy of Notchling and started this one in its place, with the stopped process id.",
        why: "Shows that the app signalled a process, and which one.",
        default: On,
        lock: Lock::Always("Stopping a process is part of the audit trail."),
        sinks: AUDIT | ACTIVITY | DIAG,
        durability: Durability::Push,
        level: Level::Warn,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::No,
        keep_days: 0,
        fields {
            pid: Count,
        }
    }
    DaemonStopped = "daemon.stopped", kv 1 {
        title: "Daemon Stopped",
        records: "The daemon stopped, why, and how long it had been running.",
        why: "A start with no stop before it means the daemon was killed or crashed.",
        default: On,
        lock: Lock::Always("A clean stop is what tells a gap from a crash."),
        sinks: AUDIT | DIAG,
        durability: Durability::Push,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::No,
        keep_days: 0,
        fields {
            cause: StopCause,
            uptime_ms: Millis,
        }
    }
    AppAttached = "app.attached", kv 1 {
        title: "App Connected",
        records: "The app connected to the daemon with the app tier: its version, program and process id.",
        why: "Shows when Notchling's own app was attached, which is when approvals can be answered.",
        default: On,
        lock: Lock::Always("Approvals depend on the app being attached."),
        sinks: AUDIT | ACTIVITY,
        durability: Durability::Push,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::No,
        keep_days: 0,
        fields {
            version: Version,
            exe: Exe,
            pid: Count,
        }
    }
    AppDetached = "app.detached", kv 1 {
        title: "App Disconnected",
        records: "The app's connection ended, either because it quit or because it dropped, and how long it was attached.",
        why: "A dropped connection stands in for an app crash or a kill.",
        default: On,
        lock: Lock::Always("A gap in the app's presence is part of the audit trail."),
        sinks: AUDIT | ACTIVITY,
        durability: Durability::Push,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::No,
        keep_days: 0,
        fields {
            cause: DetachCause,
            attached_ms: Millis,
        }
    }
    ClusterStepTaken = "cluster.step", kv 1 {
        title: "Cluster Steps",
        records: "Something happened between this Mac and another machine in its cluster: a request refused, a call run for a member, a step down, a failed save or a failed listen.",
        why: "Shows what other machines asked this Mac to do and what went wrong with the link. The call's arguments and any message text are never recorded.",
        default: On,
        lock: Lock::Always("What another machine runs on this Mac is part of the audit trail."),
        sinks: AUDIT | ACTIVITY | DIAG,
        durability: Durability::Push,
        level: Level::Info,
        emitters: &[Proc::Daemon],
        agents_read: AgentsRead::No,
        keep_days: 0,
        fields {
            step: ClusterStep,
            peer: Option<Ref<Machine>>,
            op: Option<Op>,
        }
    }
}
