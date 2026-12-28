CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS drafts (
    row_id TEXT PRIMARY KEY, text TEXT NOT NULL, updated_ms INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS docs (name TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS inbox (
    id TEXT PRIMARY KEY, value TEXT NOT NULL, updated_ms INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS outbox (
    n INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    session TEXT NOT NULL,
    tool TEXT NOT NULL,
    kind TEXT NOT NULL,
    text TEXT NOT NULL,
    options TEXT,
    via TEXT NOT NULL,
    state TEXT NOT NULL,
    why TEXT,
    clear_box INTEGER NOT NULL DEFAULT 0,
    queued_ms INTEGER NOT NULL,
    updated_ms INTEGER NOT NULL,
    attempt_ms INTEGER,
    seen_before INTEGER,
    queued_before INTEGER,
    tries INTEGER NOT NULL DEFAULT 0,
    next_ms INTEGER,
    noticed_ms INTEGER,
    anchor_file TEXT,
    anchor_slack_ms INTEGER,
    aside_at_ms INTEGER,
    aside_ms INTEGER,
    hold_ms INTEGER,
    joined INTEGER NOT NULL DEFAULT 0,
    awaited INTEGER NOT NULL DEFAULT 0,
    strike INTEGER NOT NULL DEFAULT 0,
    done_from INTEGER,
    woke INTEGER NOT NULL DEFAULT 0,
    unsent INTEGER NOT NULL DEFAULT 0,
    handed INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS outbox_session ON outbox(session, n);
CREATE INDEX IF NOT EXISTS outbox_age ON outbox(queued_ms);
CREATE TABLE IF NOT EXISTS asks (
    n INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    key TEXT NOT NULL,
    session TEXT NOT NULL,
    session_id TEXT,
    asker TEXT NOT NULL,
    agent_id TEXT,
    label TEXT,
    agent_type TEXT,
    model TEXT,
    tool_use_id TEXT,
    folder TEXT,
    branch TEXT,
    question TEXT NOT NULL,
    choices TEXT,
    main_may_answer INTEGER NOT NULL DEFAULT 0,
    mode TEXT NOT NULL,
    deadline_ms INTEGER,
    pid INTEGER NOT NULL,
    pid_start INTEGER,
    state TEXT NOT NULL,
    answer TEXT,
    choice INTEGER,
    by TEXT,
    inbox_id TEXT,
    created_ms INTEGER NOT NULL,
    updated_ms INTEGER NOT NULL,
    closed_ms INTEGER
);
CREATE INDEX IF NOT EXISTS asks_session ON asks(session, n);
CREATE INDEX IF NOT EXISTS asks_state ON asks(state);
CREATE TABLE IF NOT EXISTS consents (
    n INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL,
    target TEXT NOT NULL,
    change TEXT NOT NULL,
    facts TEXT NOT NULL,
    parts TEXT,
    parts_allowed TEXT,
    reason TEXT,
    note TEXT,
    session TEXT,
    tool TEXT NOT NULL,
    verified INTEGER NOT NULL DEFAULT 0,
    root TEXT,
    folder TEXT,
    organization TEXT,
    pid INTEGER NOT NULL,
    pid_start INTEGER,
    idem_key TEXT,
    request TEXT NOT NULL DEFAULT 'null',
    extended INTEGER NOT NULL DEFAULT 0,
    state TEXT NOT NULL,
    answer_on TEXT NOT NULL,
    applied_by TEXT NOT NULL,
    created_ms INTEGER NOT NULL,
    expires_ms INTEGER NOT NULL,
    answered_ms INTEGER,
    by TEXT,
    used_ms INTEGER,
    used_op_id TEXT,
    result TEXT,
    closed_ms INTEGER
);
CREATE INDEX IF NOT EXISTS consents_state ON consents(state);
CREATE INDEX IF NOT EXISTS consents_session ON consents(session, n);
CREATE UNIQUE INDEX IF NOT EXISTS consents_retry
    ON consents(json_extract(change, '$.retryOf'))
    WHERE json_extract(change, '$.retryOf') IS NOT NULL;
CREATE TABLE IF NOT EXISTS bot_instances (
    bot TEXT NOT NULL,
    project TEXT NOT NULL,
    organization TEXT NOT NULL,
    level TEXT NOT NULL,
    follow TEXT NOT NULL,
    template_id TEXT NOT NULL,
    template_version INTEGER NOT NULL,
    template_hash TEXT NOT NULL,
    PRIMARY KEY (bot, project));
CREATE INDEX IF NOT EXISTS bot_instances_level ON bot_instances(level);
CREATE TABLE IF NOT EXISTS bot_personal (
    organization TEXT NOT NULL, bot TEXT NOT NULL,
    installed_hash TEXT NOT NULL, installed_ms INTEGER NOT NULL,
    installed_by TEXT NOT NULL, paused INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (organization, bot));
CREATE TABLE IF NOT EXISTS bot_souls (
    organization TEXT NOT NULL, bot TEXT NOT NULL, n INTEGER NOT NULL,
    sha256 TEXT NOT NULL, by TEXT NOT NULL, at_ms INTEGER NOT NULL,
    text TEXT NOT NULL, avatar TEXT,
    PRIMARY KEY (organization, bot, n));
CREATE TABLE IF NOT EXISTS bot_skills (organization TEXT NOT NULL, bot TEXT NOT NULL, name TEXT NOT NULL, description TEXT NOT NULL, source TEXT NOT NULL, origin TEXT NOT NULL,
    sha256 TEXT NOT NULL, size INTEGER NOT NULL, at_ms INTEGER NOT NULL, by TEXT NOT NULL, card TEXT, enabled INTEGER NOT NULL, PRIMARY KEY (organization, bot, name));
CREATE TABLE IF NOT EXISTS bot_grants (
    bot TEXT NOT NULL,
    project TEXT NOT NULL,
    card_id TEXT NOT NULL,
    tools TEXT NOT NULL,
    paths TEXT NOT NULL,
    network TEXT NOT NULL,
    commands TEXT NOT NULL,
    expires_at INTEGER NOT NULL,
    PRIMARY KEY (bot, project, card_id));
CREATE TABLE IF NOT EXISTS bot_triggers (
    id TEXT PRIMARY KEY,
    bot TEXT NOT NULL,
    project TEXT NOT NULL,
    kind TEXT NOT NULL,
    expr TEXT,
    tz TEXT,
    at_ms INTEGER,
    event TEXT,
    recipe TEXT NOT NULL,
    hours_start INTEGER,
    hours_end INTEGER,
    overlap TEXT NOT NULL,
    catch_up TEXT NOT NULL,
    budget_share INTEGER NOT NULL,
    on_flag INTEGER NOT NULL,
    since_ms INTEGER NOT NULL,
    last_fired_ms INTEGER);
CREATE INDEX IF NOT EXISTS bot_triggers_bot ON bot_triggers(bot, project);
CREATE TABLE IF NOT EXISTS bot_runs (
    id TEXT PRIMARY KEY,
    item TEXT,
    trigger_id TEXT,
    machine TEXT NOT NULL,
    tool TEXT NOT NULL,
    model TEXT NOT NULL,
    idem_key TEXT NOT NULL UNIQUE,
    started_ms INTEGER NOT NULL,
    ended_ms INTEGER,
    outcome TEXT);
CREATE INDEX IF NOT EXISTS bot_runs_trigger ON bot_runs(trigger_id, started_ms);
CREATE TABLE IF NOT EXISTS work_items (
    id TEXT PRIMARY KEY,
    project TEXT NOT NULL,
    parent TEXT,
    kind TEXT NOT NULL,
    title TEXT NOT NULL,
    state TEXT NOT NULL,
    owner TEXT,
    priority TEXT NOT NULL,
    dedupe_key TEXT,
    links TEXT NOT NULL,
    created_ms INTEGER NOT NULL,
    updated_ms INTEGER NOT NULL);
DROP INDEX IF EXISTS work_items_dedupe;
CREATE UNIQUE INDEX IF NOT EXISTS work_items_open_key
    ON work_items(project, dedupe_key)
    WHERE dedupe_key IS NOT NULL AND state NOT IN ('done', 'closed');
CREATE INDEX IF NOT EXISTS work_items_state ON work_items(project, state);
CREATE TABLE IF NOT EXISTS work_tasks (
    item TEXT NOT NULL,
    id TEXT NOT NULL,
    title TEXT NOT NULL,
    status TEXT NOT NULL,
    ord INTEGER NOT NULL,
    PRIMARY KEY (item, id));
CREATE TABLE IF NOT EXISTS work_leases (
    item TEXT PRIMARY KEY,
    holder TEXT NOT NULL,
    heartbeat_ms INTEGER NOT NULL,
    expires_ms INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS work_events (
    n INTEGER PRIMARY KEY AUTOINCREMENT,
    item TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    kind TEXT NOT NULL,
    from_state TEXT,
    to_state TEXT,
    run TEXT,
    count INTEGER);
CREATE INDEX IF NOT EXISTS work_events_item ON work_events(item, n);
CREATE TABLE IF NOT EXISTS work_notes (
    n INTEGER PRIMARY KEY AUTOINCREMENT,
    item TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    kind TEXT NOT NULL,
    by TEXT NOT NULL,
    text TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS work_notes_item ON work_notes(item, n);
CREATE TABLE IF NOT EXISTS bot_quota (
    who TEXT NOT NULL,
    day INTEGER NOT NULL,
    kind TEXT NOT NULL,
    used INTEGER NOT NULL,
    PRIMARY KEY (who, day, kind));
CREATE TABLE IF NOT EXISTS bot_priority (
    project TEXT PRIMARY KEY,
    priority TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS bot_projects (
    project TEXT PRIMARY KEY,
    repo TEXT NOT NULL,
    root TEXT NOT NULL,
    trusted TEXT NOT NULL DEFAULT '[]');
CREATE TABLE IF NOT EXISTS bot_poll (
    bot TEXT NOT NULL,
    project TEXT NOT NULL,
    etag TEXT,
    state TEXT NOT NULL,
    PRIMARY KEY (bot, project));
CREATE TABLE IF NOT EXISTS bot_reviews (
    n INTEGER PRIMARY KEY AUTOINCREMENT,
    project TEXT NOT NULL,
    repo TEXT NOT NULL,
    pull INTEGER NOT NULL,
    head_sha TEXT NOT NULL,
    run TEXT NOT NULL,
    output TEXT NOT NULL,
    verdict TEXT NOT NULL,
    total INTEGER NOT NULL,
    high INTEGER NOT NULL,
    medium INTEGER NOT NULL,
    low INTEGER NOT NULL,
    too_large INTEGER NOT NULL,
    created_ms INTEGER NOT NULL,
    digested_ms INTEGER,
    UNIQUE (project, repo, pull, head_sha));
CREATE TABLE IF NOT EXISTS bot_review_feedback (
    digest TEXT PRIMARY KEY,
    project TEXT NOT NULL,
    useful INTEGER NOT NULL,
    findings INTEGER NOT NULL,
    at_ms INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS bot_outputs (
    n INTEGER PRIMARY KEY AUTOINCREMENT,
    sha TEXT NOT NULL,
    kind TEXT NOT NULL,
    mime TEXT NOT NULL,
    size INTEGER NOT NULL,
    run TEXT NOT NULL,
    item TEXT,
    bot TEXT NOT NULL,
    project TEXT NOT NULL,
    trust TEXT NOT NULL,
    created_ms INTEGER NOT NULL,
    pinned INTEGER NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS bot_outputs_sha ON bot_outputs(sha);
CREATE INDEX IF NOT EXISTS bot_outputs_run ON bot_outputs(run);
CREATE TABLE IF NOT EXISTS bot_run_sessions (
    run TEXT NOT NULL,
    session TEXT NOT NULL,
    tool TEXT NOT NULL,
    pid INTEGER,
    bound_ms INTEGER NOT NULL,
    PRIMARY KEY (run, session));
CREATE INDEX IF NOT EXISTS bot_run_sessions_session ON bot_run_sessions(session);
CREATE TABLE IF NOT EXISTS work_links (
    item TEXT NOT NULL,
    kind TEXT NOT NULL,
    ref TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    PRIMARY KEY (item, kind, ref));
CREATE TABLE IF NOT EXISTS work_reports (
    run TEXT PRIMARY KEY,
    item TEXT NOT NULL,
    outcome TEXT NOT NULL,
    summary TEXT NOT NULL,
    result_sha TEXT,
    question TEXT,
    choices TEXT,
    at_ms INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS work_reports_item ON work_reports(item, at_ms);
CREATE TABLE IF NOT EXISTS bot_publishes (
    key TEXT PRIMARY KEY, organization TEXT NOT NULL, project TEXT NOT NULL,
    item TEXT NOT NULL, run TEXT, action TEXT NOT NULL, target TEXT NOT NULL,
    state TEXT NOT NULL, sha TEXT, number INTEGER, url TEXT, error TEXT,
    created_ms INTEGER NOT NULL, done_ms INTEGER);
CREATE INDEX IF NOT EXISTS bot_publishes_item ON bot_publishes(item, created_ms);
CREATE TABLE IF NOT EXISTS bot_issue_policy (
    project TEXT PRIMARY KEY, policy TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS bot_issues (
    repo TEXT NOT NULL, number INTEGER NOT NULL, organization TEXT NOT NULL,
    project TEXT NOT NULL, title_key TEXT NOT NULL, title TEXT NOT NULL,
    filer TEXT NOT NULL, decision TEXT NOT NULL, why TEXT NOT NULL,
    created_ms INTEGER NOT NULL, decided_ms INTEGER NOT NULL,
    PRIMARY KEY (repo, number));
CREATE INDEX IF NOT EXISTS bot_issues_project ON bot_issues(project, created_ms);
CREATE TABLE IF NOT EXISTS bot_verdicts (
    repo TEXT NOT NULL, number INTEGER NOT NULL, project TEXT NOT NULL,
    class TEXT NOT NULL, outcome TEXT NOT NULL, detail TEXT NOT NULL,
    duplicate_of INTEGER, missing TEXT NOT NULL, test TEXT, issue_hash TEXT NOT NULL,
    created_ms INTEGER NOT NULL, PRIMARY KEY (repo, number));
CREATE INDEX IF NOT EXISTS bot_verdicts_project ON bot_verdicts(project, created_ms);
CREATE TABLE IF NOT EXISTS bot_head_passes (
    repo TEXT NOT NULL, pull INTEGER NOT NULL, head TEXT NOT NULL,
    passed INTEGER NOT NULL, reason TEXT NOT NULL, links TEXT NOT NULL,
    bugs TEXT NOT NULL, body TEXT NOT NULL,
    created_ms INTEGER NOT NULL, PRIMARY KEY (repo, pull, head));
CREATE TABLE IF NOT EXISTS bot_checks (
    id TEXT PRIMARY KEY, organization TEXT NOT NULL, project TEXT NOT NULL,
    item TEXT NOT NULL, run TEXT, sha TEXT NOT NULL, kind TEXT NOT NULL,
    attempt INTEGER NOT NULL, node TEXT, job TEXT, state TEXT NOT NULL,
    summary TEXT, outputs TEXT, started_ms INTEGER, ended_ms INTEGER);
CREATE INDEX IF NOT EXISTS bot_checks_item ON bot_checks(item, sha);
CREATE TABLE IF NOT EXISTS bot_marks (
    organization TEXT NOT NULL, node TEXT NOT NULL, kind TEXT NOT NULL,
    at_once INTEGER NOT NULL DEFAULT 1, set_ms INTEGER NOT NULL,
    PRIMARY KEY (organization, node, kind));
CREATE TABLE IF NOT EXISTS say_grants (
    id TEXT PRIMARY KEY, tool TEXT NOT NULL, sender TEXT NOT NULL,
    receiver TEXT NOT NULL, receiver_name TEXT NOT NULL, organization TEXT NOT NULL,
    made_ms INTEGER NOT NULL, expires_ms INTEGER NOT NULL, ended_ms INTEGER);
CREATE TABLE IF NOT EXISTS work_requests (caller TEXT NOT NULL,
    op TEXT NOT NULL,
    key TEXT NOT NULL,
    args_sha TEXT NOT NULL,
    reply TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    PRIMARY KEY (caller, op, key));
PRAGMA user_version = 26;
