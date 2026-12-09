use crate::commands::{acts, read, row, waits, with_switch, Row, ACT_EXITS, READ_EXITS};

pub const ROWS: &[Row] = &[
    waits(row(
        "cluster add",
        "notchling cluster add <machine> | notchling cluster add --address <address> [--name <name>]; each takes [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json] [--socket <path>]",
        "join a machine of your organization to the cluster, or add one that is not in Machines yet by its address (the login user, an at sign and the host; a generic name is refused): one card shows the whole plan (each step, as which user, whether an admin password is needed) and one yes runs it, adding the machine and turning Cluster Node on in the same plan; a machine with Cluster Node off gets it turned on in the same plan; the join token is made and used inside the daemon and never reaches you",
        &[with_switch(acts("cluster.add"), "cluster")],
        "request",
        true,
        ACT_EXITS,
        "notchling-cluster",
    )),
    row(
        "cluster add status",
        "notchling cluster add status [<machine>] [--json] [--socket <path>]",
        "read the latest cluster add this session asked for: its card state, each step as done, waiting or failed with the reason, and after the join one health line (reachable, version)",
        &[read("cluster.add.status")],
        "none",
        true,
        READ_EXITS,
        "notchling-cluster",
    ),
    waits(row(
    "cluster create",
    "notchling cluster create <name> | notchling cluster token | notchling cluster invite --node <id> --name <name> [--role master|worker] [--acting on|off] | notchling cluster member <node> [--role master|worker] [--delegation on|off] | notchling cluster failover on|off|30m|1h | notchling cluster main <session> [on|off] | notchling cluster allow <node> <secret>... | notchling cluster remove <node> | notchling cluster move-home <node> | notchling cluster move-now; each takes [--reason <text>] [--no-wait] [--timeout <seconds>] [--expires-in <seconds>] [--key <text>] [--retry-of <id>] [--dry-run] [--json]",
    "change the cluster of your organization; the user says yes on a card on the Mac that names the machine and the change; token and invite give the join token once, to this session, with notchling consent <id>",
    &[with_switch(acts("cluster.admin.request"), "cluster")],
    "request",
    true,
    ACT_EXITS,
    "notchling-cluster",
)),
];
