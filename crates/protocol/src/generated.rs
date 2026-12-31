//! The `agentconsole.v1` wire types, generated from `protocol/agentconsole.v1.schema.json` by
//! `tools/protocol/gen.py`. @generated: do not edit by hand; change the schema and run the generator.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Why the Mac refused a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ErrorCode {
    #[serde(rename = "unauthorized")]
    Unauthorized,
    #[serde(rename = "not_found")]
    NotFound,
    #[serde(rename = "view_only")]
    ViewOnly,
    #[serde(rename = "invalid")]
    Invalid,
    #[serde(rename = "busy")]
    Busy,
    #[serde(rename = "not_reachable")]
    NotReachable,
    #[serde(rename = "internal")]
    Internal,
    #[serde(rename = "primary_unreachable")]
    PrimaryUnreachable,
    #[serde(other)]
    Unknown,
}

/// What the session is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SessionState {
    #[serde(rename = "needsInput")]
    NeedsInput,
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "done")]
    Done,
    #[serde(rename = "exited")]
    Exited,
    #[serde(other)]
    Unknown,
}

/// How the Mac can reach a session: its own pty (console), a background job (job), or not at all (viewOnly).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SessionControl {
    #[serde(rename = "console")]
    Console,
    #[serde(rename = "job")]
    Job,
    #[serde(rename = "viewOnly")]
    ViewOnly,
    #[serde(other)]
    Unknown,
}

/// Who wrote a chat message. Tool calls of one step arrive as one tools message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChatRole {
    #[serde(rename = "user")]
    User,
    #[serde(rename = "assistant")]
    Assistant,
    #[serde(rename = "tools")]
    Tools,
    #[serde(other)]
    Unknown,
}

/// A `!` shell command (text is the command, output what it printed) or the notice that the conversation was compacted. Absent for a normal message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChatKind {
    #[serde(rename = "shell")]
    Shell,
    #[serde(rename = "compaction")]
    Compaction,
    #[serde(other)]
    Unknown,
}

/// A permission (allow or deny) or a question with options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PromptKind {
    #[serde(rename = "permission")]
    Permission,
    #[serde(rename = "question")]
    Question,
    #[serde(other)]
    Unknown,
}

/// Whether the subagent is still working.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SubagentState {
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "done")]
    Done,
    #[serde(other)]
    Unknown,
}

/// Where a chat picture came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ImageOrigin {
    #[serde(rename = "user")]
    User,
    #[serde(rename = "toolResult")]
    ToolResult,
    #[serde(rename = "file")]
    File,
    #[serde(other)]
    Unknown,
}

/// Which tab of the viz bundle a spec fills.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VizKind {
    #[serde(rename = "flow")]
    Flow,
    #[serde(rename = "diagram")]
    Diagram,
    #[serde(rename = "entity")]
    Entity,
    #[serde(rename = "chart")]
    Chart,
    #[serde(other)]
    Unknown,
}

/// A subagent a session started.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Subagent {
    pub id: String,
    /// The agent type, for example Explore.
    pub r#type: String,
    pub description: String,
    pub model: String,
    /// 1 for a subagent of the session, 2 for one of its subagents.
    pub depth: i64,
    #[serde(default)]
    pub finished: bool,
    pub state: SubagentState,
    /// Milliseconds since 1970-01-01 UTC.
    pub last_activity: f64,
}

/// One question of an AskUserQuestion prompt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptQuestion {
    pub header: String,
    pub question: String,
    pub options: Vec<String>,
    pub multi_select: bool,
}

/// A question or permission a hook on the Mac is waiting on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Prompt {
    pub request_id: String,
    pub session_id: String,
    pub kind: PromptKind,
    pub tool_name: String,
    pub summary: String,
    /// Empty for a permission.
    pub questions: Vec<PromptQuestion>,
    /// Milliseconds since 1970-01-01 UTC.
    pub created: f64,
}

/// The personal bot a session belongs to, with how the phone draws it. Sent only on a bot's session. Additive: an older Mac sends none, an older phone ignores it and lists the session as before.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionBot {
    /// The bot's name, its id in the store.
    pub name: String,
    /// The name shown to the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// One emoji or up to two letters from the soul.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    /// A #rrggbb colour from the soul.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
    #[serde(default)]
    pub paused: bool,
}

/// The last answer of Gate on Stop for this session: the project's fast checks run when the agent ends a turn. Sent only when the project has the gate on and it answered. Additive: an older Mac sends none, an older phone ignores it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionGate {
    /// pass, block (the checks failed and the agent was sent back) or gave_up (they failed maxRetries times; an Inbox card asks the user).
    pub verdict: String,
    /// A short summary of the failing checks, when not pass.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Failed attempts in this turn chain.
    #[serde(default)]
    pub attempts: i64,
    /// When the gate answered, ISO 8601.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
}

/// Whether the Mac can take a view-only session over. Only on view-only sessions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Takeover {
    /// Can be resumed right now.
    pub available: bool,
    /// Why not, when it can't.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The original is still running but the Mac can stop it (session.takeover with stopOriginal) and resume.
    #[serde(default)]
    pub stoppable: bool,
    /// The original is mid-turn: stopping it interrupts the turn.
    #[serde(default)]
    pub busy: bool,
}

/// Additive: the node a session runs on in a cluster; an older phone ignores it. Absent for the Mac's own sessions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionNode {
    /// The node's id.
    pub id: String,
    /// The name to show.
    pub name: String,
    /// False while the node can't be reached; its sessions stay listed.
    pub online: bool,
}

/// A cheap marker of Claude's newest reply. A new id means a new reply.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LastMessage {
    pub id: String,
    /// The first lines of the reply.
    pub text: String,
}

/// One limit of the account a session runs on, as a percentage used.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limit {
    /// For example 5h or Week.
    pub label: String,
    pub percent: f64,
    /// Milliseconds since 1970-01-01 UTC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<f64>,
}

/// What the chat header shows: the context in use, the model's window and the account's limits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Facts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<i64>,
    /// Absent when the window is unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The reasoning effort on the session's latest reply ("high", "xhigh"). Absent when the transcript doesn't say; older Macs never send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    pub limits: Vec<Limit>,
}

/// One session the Mac knows about.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub name: String,
    /// Last path component of cwd.
    pub project: String,
    pub cwd: String,
    /// cli, desktop, job, sdk, or the raw entrypoint the session reported.
    pub entrypoint: String,
    pub state: SessionState,
    pub control: SessionControl,
    /// Milliseconds since 1970-01-01 UTC.
    pub status_updated_at: f64,
    /// Milliseconds since 1970-01-01 UTC.
    pub started_at: f64,
    /// Milliseconds since 1970-01-01 UTC.
    pub last_activity: f64,
    #[serde(default)]
    pub subagents: Vec<Subagent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<Prompt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub takeover: Option<Takeover>,
    /// What a working session is doing, for example Editing main.swift.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facts: Option<Facts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_message: Option<LastMessage>,
    /// claude, codex, agy or notchling (a Notchling Agent session: the phone lists and reads it, and it is view only until the Mac can answer it). Additive: an older Mac sends none, an older phone ignores it.
    #[serde(default = "default_session_tool")]
    pub tool: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<SessionNode>,
    /// True when the session's folder (cwd) no longer exists on the Mac that owns the session, so it cannot be replied to or resumed. Sent only when true. Additive: an older Mac sends none (read as false), an older phone ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_gone: Option<bool>,
    /// True while a Notchling Agent session's conversation is being compacted. The state stays done: no turn runs, so there is no finished turn to announce. Sent only when true. Additive: an older Mac sends none (read as false), an older phone ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compacting: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<SessionBot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<SessionGate>,
    /// Why the session's last turn failed, secrets masked. Sent until the next turn starts, and never for a turn the user stopped. The phone says it under the chat unless the chat already shows it. Additive: an older Mac sends none, an older phone ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_failed: Option<String>,
    /// The next prompt Claude Code suggests for an idle background job, as it shows in the job's input box. Sent only while the job is idle and has one. The phone shows it as grey text in an empty reply box and takes it on a tap; it is never sent by itself. Additive: an older Mac sends none, an older phone ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested_reply: Option<String>,
    /// The saved account pinned to this session, when it has one instead of following the active account. Additive: an older Mac sends none, an older phone ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<SessionAccount>,
}

fn default_session_tool() -> String {
    "claude".to_string()
}

/// A saved account pinned to a session, with its opaque id and masked label (never a raw account id or email).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionAccount {
    pub id: String,
    pub label: String,
}

/// A picture a chat message refers to. Only this description travels in the chat; the bytes come from chat.image.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Image {
    pub id: String,
    pub media_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<i64>,
    pub origin: ImageOrigin,
    /// Size of the original.
    #[serde(default)]
    pub bytes: i64,
}

/// One tool call inside a tools message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolStep {
    pub name: String,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// One string per row: "+added", "-removed", " context". Absent when there is no diff.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<Vec<String>>,
}

/// One message of a conversation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub id: String,
    pub role: ChatRole,
    pub text: String,
    /// Milliseconds since 1970-01-01 UTC.
    pub time: f64,
    /// On tools messages: for example Read 2 files, ran 1 shell command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_summary: Option<String>,
    /// Sent while the agent was working and not yet taken by it.
    #[serde(default)]
    pub queued: bool,
    #[serde(default)]
    pub images: Vec<Image>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<ChatKind>,
    /// On tools messages: the calls with input, output and diff. Absent when there are none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<Vec<ToolStep>>,
    /// On shell messages: what the command printed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// Additive. On user messages: the full text of each pasted block, in the order of the [Pasted text] placeholders in text. Absent when there are none or the message was cut to fit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pastes: Option<Vec<String>>,
    /// Additive. On a personal bot's messages: the media the message carries. Absent when there are none; an older phone shows the text alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<Vec<MediaRef>>,
}

/// A slash command a session can run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Command {
    /// Without the leading slash.
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub argument_hint: Option<String>,
    /// Where the command goes: message, terminal, option, app or compact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    /// Where the command goes when given a value, if different from route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route_with_value: Option<String>,
    /// Where the command came from: built_in, custom, plugin or session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Whether the command can run in this session right now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available: Option<bool>,
}

/// An empty-state message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VizMessage {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Why a spec could not be built.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VizFailure {
    pub title: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// One tool call in a flow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlowCall {
    pub tool: String,
    pub target: String,
    pub subagent: bool,
    pub edit: bool,
    /// Milliseconds since 1970-01-01 UTC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<f64>,
}

/// One user turn with its calls.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlowTurn {
    pub index: i64,
    pub prompt: String,
    pub calls: Vec<FlowCall>,
}

/// A file the session touched.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlowFile {
    pub path: String,
    pub name: String,
    pub count: i64,
}

/// The flow tab: what the session did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_stat: Option<String>,
    pub files: Vec<FlowFile>,
    pub turns: Vec<FlowTurn>,
    pub total_calls: i64,
}

/// A diagram the conversation produced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiagramBlock {
    pub id: String,
    pub label: String,
    /// Mermaid source.
    pub source: String,
    pub origin: String,
    /// Milliseconds since 1970-01-01 UTC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<f64>,
}

/// The diagram tab.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiagramSpec {
    /// Newest first.
    pub blocks: Vec<DiagramBlock>,
}

/// A schema file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityFile {
    pub path: String,
    pub tables: i64,
}

/// A table of the entity diagram.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityTable {
    /// Identifier as drawn in the diagram.
    pub id: String,
    pub name: String,
    pub columns: i64,
}

/// A relation between tables, in the order of the diagram's lines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityLink {
    pub from: String,
    pub to: String,
    pub inferred: bool,
}

/// The entity tab: a database schema as a Mermaid ER diagram.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntitySpec {
    pub mermaid: String,
    pub tables: Vec<EntityTable>,
    pub links: Vec<EntityLink>,
    pub files: Vec<EntityFile>,
    pub table_count: i64,
    pub relation_count: i64,
    pub inferred_count: i64,
    pub warnings: Vec<String>,
}

/// Token use at one moment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsagePoint {
    /// Milliseconds since 1970-01-01 UTC.
    pub time: f64,
    pub input: i64,
    pub output: i64,
    pub cache_creation: i64,
    pub cache_read: i64,
}

/// Token use over the session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageTotals {
    pub input: i64,
    pub output: i64,
    pub cache_creation: i64,
    pub cache_read: i64,
}

/// How often a tool ran.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChartCount {
    pub name: String,
    pub count: i64,
}

/// How many requests a model served.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelCount {
    pub model: String,
    pub count: i64,
}

/// The chart tab.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChartSpec {
    pub tokens: Vec<UsagePoint>,
    pub totals: UsageTotals,
    pub tools: Vec<ChartCount>,
    pub models: Vec<ModelCount>,
}

/// What the shared viz bundle renders for one tab. Only the field named by kind is filled, unless empty or error says why not.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VizSpec {
    pub kind: VizKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty: Option<VizMessage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<VizFailure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<FlowSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagram: Option<DiagramSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity: Option<EntitySpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chart: Option<ChartSpec>,
}

/// One button an inbox item offers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InboxAction {
    /// One of allow, allow_once, allow_always, deny, continue, cancel, done, open, and, from a cluster, move_here, move_anyway, take_back, keep, wait_for and continue_here, and, for a question an agent asks, choice_1 to choice_6, one per choice. open is for the Mac only: the phone shows it disabled and the Mac refuses it. move_here, move_anyway, take_back and continue_here change where sessions run, so a phone asks before it answers with one.
    pub id: String,
    pub label: String,
    /// The main button of the item.
    pub primary: bool,
}

/// One notification the Mac's inbox holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxItem {
    pub id: String,
    /// secret_approval, secret_request, limit_notice, action_failed or notice, and, from a cluster, primary_unreachable (and its confirm item, primary-unreachable:N:confirm), no_primary, primary_back and session_waits, for a question an agent asks, question, and, for an agent's request for the user's yes, consent (its actions are by label: allow and deny where a phone may answer, else deny and open); a phone treats a kind it doesn't know as notice.
    pub kind: String,
    pub title: String,
    pub detail: String,
    /// Where the item came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<InboxItemSource>,
    pub created_ms: i64,
    /// When an open item stops waiting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_ms: Option<i64>,
    /// When the item was answered, expired or withdrawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_ms: Option<i64>,
    pub actions: Vec<InboxAction>,
    /// open, answered, expired or withdrawn.
    pub state: String,
    /// The action id that answered it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    /// mac or phone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_by: Option<String>,
    pub seen: bool,
    /// On an open item: true when it waits for the user and counts in the Inbox number, false when it only informs. Left out by an older Mac and on a closed item; a reader then counts every open item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs_you: Option<bool>,
    /// True while something waits on this item: an agent, a vault request, a cluster step. Live: a Mac does not keep it across a restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocking: Option<bool>,
    /// When the wait began, in ms. Live, like blocking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_since: Option<i64>,
    /// What waits: cli, ask, vault or cluster. Live, like blocking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiter: Option<String>,
    /// What a banner, a notch card or a menu may offer, as action names: allow, deny, change, open, reply, dismiss, open_form or cancel. Mac only; actions is what a phone may press.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alert_actions: Option<Vec<String>>,
    /// The user's note with the answer, at most 300 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// How an answered item ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<InboxItemOutcome>,
    /// Where the item came from, for a person to read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<InboxItemPlace>,
    /// The work item a bots card is about, so the phone can open its room.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_item: Option<String>,
    /// The project of that work item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The lines of a bot's grant card (a bot_change consent for a grant). It is for reading: a grant is answered on the Mac.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant: Option<InboxGrant>,
    /// The Verifier's verdict on a GitHub issue, on its card (a consent with send and discard). An older phone shows the card from title and detail, which hold the same text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<InboxVerdict>,
}

/// Where the item came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InboxItemSource {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<String>,
}

/// How an answered item ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxItemOutcome {
    /// applying, applied, failed or withdrawn.
    pub state: String,
    /// Why it failed or was withdrawn, at most 300 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub at_ms: i64,
}

/// Where the item came from, for a person to read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxItemPlace {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

/// First message on a connection from a paired phone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HelloRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The device token pair returned.
    pub token: String,
}

/// First message from a phone that is pairing with the one-time code; the Mac shows its approval sheet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The 8-character one-time code.
    pub code: String,
    /// The phone.
    pub device: PairRequestDevice,
}

/// The phone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairRequestDevice {
    pub name: String,
    /// ios, android; defaults to unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
}

/// Keep-alive; answered with the Mac's clock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PingRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
}

/// All sessions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionsListRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
}

/// One page of a conversation: the newest limit messages, or the ones before or after a message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatGetRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The session's id.
    pub session_id: String,
    /// Read a subagent's conversation instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent_id: Option<String>,
    /// 1 to 200, default 50.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<i64>,
    /// Id of the oldest message the phone has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// Id of the newest message the phone has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

/// The viz specs of a session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VizGetRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The session's id.
    pub session_id: String,
    /// Also build the entity spec.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity: Option<bool>,
}

/// A JPEG of a localhost page. The Mac answers with JSON, then a binary WEB1 frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebSnapshotRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The session's id.
    pub session_id: String,
    /// 100 to 1200, default 400.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<i64>,
    /// An http(s) URL on localhost or 127.0.0.1; absent: the session's own web URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// Types a message into a session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionMessageRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The session's id.
    pub session_id: String,
    /// 1 to 20000 characters.
    pub text: String,
    /// Additive: one value the phone makes up for each command it sends and repeats unchanged on every retry. A Standby that holds or relays the command uses it to tell a retry of the same command from a different command. Without it, the request id, op and arguments stand in. An older Mac ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// Interrupts the running turn so the queued message runs next.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSendNowRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The session's id.
    pub session_id: String,
    /// Additive: one value the phone makes up for each command it sends and repeats unchanged on every retry. A Standby that holds or relays the command uses it to tell a retry of the same command from a different command. Without it, the request id, op and arguments stand in. An older Mac ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// Additive: runs an available compact slash command on a session. Refuses options, modes, and any other route. An older Mac refuses it as an unknown op.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCommandRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The session's id.
    pub session_id: String,
    /// The slash command line, such as /compact or /compact keep the tests.
    pub command: String,
    /// One value the phone makes up for each command it sends and repeats unchanged on every retry so a retry runs once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// Starts a photo upload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionImageBeginRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The session's id.
    pub session_id: String,
    /// Size of the photo, at most 6 MiB.
    pub bytes: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
}

/// One piece of a photo, in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionImageChunkRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    pub upload_id: String,
    /// 0, 1, 2, ...
    pub seq: i64,
    /// Base64 of at most 96 KiB.
    pub data: String,
}

/// Finishes a photo upload; its path goes to the session with the caption.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionImageEndRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    pub upload_id: String,
}

/// The slash commands of a session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandsListRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The session's id.
    pub session_id: String,
}

/// Answers a permission (allow) or a question (choice or text).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptAnswerRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    pub request_id: String,
    /// For a permission.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow: Option<bool>,
    /// For a question: a 1-based option number or an option label; an array with one entry per question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choice: Option<Value>,
    /// A free-text answer to a single question, at most 500 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Additive: one value the phone makes up for each command it sends and repeats unchanged on every retry. A Standby that holds or relays the command uses it to tell a retry of the same command from a different command. Without it, the request id, op and arguments stand in. An older Mac ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// Starts a Claude Code session in a folder inside the Mac's home.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionNewRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// An absolute path.
    pub cwd: String,
    /// default, opus, sonnet or haiku.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// A model id from the `models` of sessions.list, such as claude-opus-5-5 (a [1m] or date suffix is accepted). Wins over `model` when both are sent; the Mac answers invalid for an id it doesn't list. An older Mac ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    /// Additive: one value the phone makes up for each command it sends and repeats unchanged on every retry. A Standby that holds or relays the command uses it to tell a retry of the same command from a different command. Without it, the request id, op and arguments stand in. An older Mac ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// A JPEG of a picture in the chat. The Mac answers with JSON, then a binary IMG1 frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatImageRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The session's id.
    pub session_id: String,
    pub image_id: String,
    /// 64 to 1600, default 800.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_width: Option<i64>,
}

/// Resumes a view-only session in a terminal the Mac owns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionTakeoverRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The session's id.
    pub session_id: String,
    /// Stop the original claude process first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_original: Option<bool>,
}

/// Folders sessions ran in recently.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectsRecentRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
}

/// Replaces what the Mac pushes to this connection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscribeRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// Push the session list and prompts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sessions: Option<bool>,
    /// Push new chat messages of this session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent_id: Option<String>,
    /// The newest message the phone already has, so the ones after it are pushed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_message_id: Option<String>,
    /// Stream the Mac's device window as PHN1 frames.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phone: Option<SubscribeRequestPhone>,
    /// Push the inbox's items, and each one raised, changed or removed after. Absent means no inbox pushes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inbox: Option<bool>,
    /// Additive: push held.changed when a command held on this Mac is added, delivered, dropped, cancelled or starts waiting. Absent means no held pushes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<bool>,
}

/// Stream the Mac's device window as PHN1 frames.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscribeRequestPhone {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_window_id: Option<i64>,
    /// 1 to 15, default 10.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<i64>,
    /// 100 to 600, default 400.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<i64>,
}

/// Stops every push.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnsubscribeRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
}

/// The Mac's notification inbox.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InboxListRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
}

/// Presses one action of an open inbox item. The first answer wins, from the Mac or a phone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxAnswerRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The inbox item's id.
    pub item_id: String,
    /// An action id the item offers; open is refused.
    pub action: String,
    /// A note with the answer, at most 300 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// The connection is authenticated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HelloResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: HelloResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HelloResponseData {
    /// The paired phone.
    pub device: HelloResponseDataDevice,
    /// The bridge wire version, 1.
    pub version: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cluster: Option<HelloCluster>,
}

/// The paired phone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HelloResponseDataDevice {
    pub id: String,
    pub name: String,
}

/// Paired: the token is shown once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: PairResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairResponseData {
    pub token: String,
    pub device_id: String,
    pub version: i64,
}

/// The Mac's clock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PingResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: PingResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PingResponseData {
    /// Milliseconds since 1970.
    pub time: i64,
}

/// All sessions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionsListResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: SessionsListResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionsListResponseData {
    pub sessions: Vec<Session>,
    /// The Claude models a new session may start on now, current ones only, as the Mac's catalog lists them. Absent from an older Mac; the phone then offers its short names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<Vec<SessionsListResponseDataModelsItem>>,
    /// Additive: when the answer comes from a copy that may be behind (a Can Be Master Mac that can't reach the primary), the time of that copy, in milliseconds since 1970. Absent for a live answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionsListResponseDataModelsItem {
    /// What `modelId` of session.new takes.
    pub id: String,
    /// The name to show.
    pub name: String,
}

/// A page of messages, oldest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatGetResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: ChatGetResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatGetResponseData {
    pub messages: Vec<ChatMessage>,
    /// There are older messages (before) or newer ones (after).
    pub has_more: bool,
    /// The after message is gone; replace what the phone has with this page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset: Option<bool>,
    /// Additive: when the answer comes from a copy that may be behind (a Can Be Master Mac that can't reach the primary), the time of that copy, in milliseconds since 1970. Absent for a live answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale: Option<i64>,
}

/// The viz specs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VizGetResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: VizGetResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VizGetResponseData {
    /// The tab to open first: flow, diagram, entity, chart or web.
    pub suggested: String,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "webURL")]
    pub web_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_candidates: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<VizSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagram: Option<VizSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chart: Option<VizSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity: Option<VizSpec>,
}

/// A WEB1 binary frame follows with the same request id; then a second answer, SentResponse.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WebSnapshotResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: WebSnapshotResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WebSnapshotResponseData {
    pub binary: bool,
    pub bytes: i64,
    pub format: String,
    pub url: String,
}

/// An IMG1 binary frame follows with the same request id; then a second answer, SentResponse.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatImageResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: ChatImageResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatImageResponseData {
    pub binary: bool,
    pub bytes: i64,
    pub format: String,
    pub image_id: String,
}

/// Done.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SentResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: SentResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SentResponseData {
    pub sent: bool,
    /// Additive: true when a Can Be Master Mac that isn't the primary passed the command on to the primary. Absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relayed: Option<bool>,
}

/// Done.
pub type SessionMessageResponse = SentResponse;

/// Done.
pub type SessionSendNowResponse = SentResponse;

/// Done.
pub type SessionCommandResponse = SentResponse;

/// Done.
pub type SessionImageEndResponse = SentResponse;

/// The upload id and the piece size to use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionImageBeginResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: SessionImageBeginResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionImageBeginResponseData {
    pub upload_id: String,
    /// Send pieces of at most this many bytes.
    pub chunk_bytes: i64,
}

/// The piece was stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionImageChunkResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: SessionImageChunkResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionImageChunkResponseData {
    /// The sequence number.
    pub received: i64,
}

/// The slash commands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandsListResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: CommandsListResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandsListResponseData {
    pub commands: Vec<Command>,
    /// Why the list is empty or not ready yet (for example not_loaded or not_here).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Whether this list names every command the tool accepts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub complete: Option<bool>,
}

/// The prompt was answered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromptAnswerResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: PromptAnswerResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromptAnswerResponseData {
    pub answered: bool,
    /// Additive: true when a Can Be Master Mac that isn't the primary passed the command on to the primary. Absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relayed: Option<bool>,
}

/// The session is starting.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionNewResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: SessionNewResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionNewResponseData {
    pub started: bool,
    /// Additive: true when a Can Be Master Mac that isn't the primary passed the command on to the primary. Absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relayed: Option<bool>,
}

/// The session to switch to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionTakeoverResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: SessionTakeoverResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionTakeoverResponseData {
    /// The new session's id; a pty: id while it is still starting.
    pub session_id: String,
    pub resumed: bool,
    /// The pid of the original claude process that was stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_pid: Option<i64>,
}

/// Recent folders.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectsRecentResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: ProjectsRecentResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectsRecentResponseData {
    pub projects: Vec<String>,
}

/// Subscribed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubscribeResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: SubscribeResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubscribeResponseData {
    pub subscribed: bool,
}

/// Unsubscribed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnsubscribeResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: UnsubscribeResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnsubscribeResponseData {
    pub subscribed: bool,
}

/// The inbox as the Mac keeps it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InboxListResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: InboxListResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InboxListResponseData {
    pub items: Vec<InboxItem>,
    /// Open items not seen yet.
    pub unread: i64,
}

/// Whether this answer was the one taken.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InboxAnswerResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: InboxAnswerResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InboxAnswerResponseData {
    /// False when the item was already answered, expired or withdrawn.
    pub answered: bool,
    pub state: String,
    /// The action that answered the item, when one did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
}

/// The Mac refused a request, or could not read the frame (then there is no id).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErrorResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// What went wrong.
    pub error: ErrorResponseError,
}

/// What went wrong.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErrorResponseError {
    pub code: ErrorCode,
    /// Text for the person, in English. Never parse it.
    pub message: String,
    /// Additive: with primary_unreachable, the name of the primary this Mac couldn't reach.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary: Option<String>,
}

/// The session list changed (also sent once on subscribe).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionsEvent {
    pub event: String,
    pub data: Vec<Session>,
}

/// A new question or permission.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptEvent {
    pub event: String,
    pub session_id: String,
    pub prompt: Prompt,
}

/// A prompt was answered elsewhere or timed out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptResolvedEvent {
    pub event: String,
    pub request_id: String,
    pub resolved: bool,
}

/// New messages in the subscribed session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatEvent {
    pub event: String,
    pub session_id: String,
    pub messages: Vec<ChatMessage>,
}

/// The person chose Open on the Mac: the phone should come to the front.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenEvent {
    pub event: String,
}

/// An inbox item was raised or changed. Sent only to a connection that subscribed with inbox: true.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InboxEvent {
    pub event: String,
    pub item: InboxItem,
}

/// An inbox item was removed from the Mac's inbox.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InboxRemovedEvent {
    pub event: String,
    /// The removed item's id.
    pub removed: String,
}

/// Additive: a Can Be Master machine of the Mac's cluster, for a phone that wants a way in when the primary is down.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterNode {
    /// The node's id.
    pub id: String,
    /// The name to show.
    pub name: String,
    /// Addresses the machine's bridge may be reached at, host:port.
    pub addrs: Vec<String>,
    /// The SHA-256 fingerprint, lower-case hex, of the certificate this machine's bridge serves.
    pub fingerprint: String,
    pub can_be_master: bool,
    /// False while the Mac answering can't reach it.
    pub online: bool,
}

/// Additive: the cluster this Mac belongs to. Absent from a Mac in no cluster and from an older Mac; the phone then knows one machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HelloCluster {
    /// The primary's node id.
    pub primary: String,
    /// The primary's term; a higher one is newer.
    pub term: i64,
    /// Every Can Be Master machine.
    pub nodes: Vec<ClusterNode>,
}

/// A command this Mac holds until the primary can be reached.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeldRef {
    /// The held command's id, for held.cancel and held.confirm.
    pub id: String,
    /// When it was held, in milliseconds since 1970.
    pub at: i64,
}

/// A command held on this Mac, in the order it will be sent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldEntry {
    pub id: String,
    /// The phone op that was held, such as session.message.
    pub op: String,
    /// The session it is for, when it is for one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// A short line to show, such as the start of the message.
    pub summary: String,
    /// When it was held, in milliseconds since 1970.
    pub at: i64,
    /// True when it was held for over an hour: it is sent only after held.confirm.
    pub waiting: bool,
    /// Additive: the key the phone sent with the command, when it sent one. held.cancel takes it in place of heldId.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// A held command that was dropped instead of sent, with the reason to show.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeldNotice {
    /// The dropped entry's id.
    pub id: String,
    /// Text for the person, in English.
    pub reason: String,
    /// When it was dropped, in milliseconds since 1970.
    pub at: i64,
}

/// The commands this Mac holds. Paired phone only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeldListRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
}

/// Drops a held command, by heldId or by key. Paired phone only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldCancelRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The held command's id. Either this or key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_id: Option<String>,
    /// Additive: the key the phone sent with the command, as an alternative to heldId. Looked up among this phone's own held and sent commands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// Sends a held command that waited over an hour, after the fresh ones. Paired phone only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldConfirmRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The held command's id.
    pub held_id: String,
}

/// The command is held on this Mac until the primary can be reached; it is not sent yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeldResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: HeldResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeldResponseData {
    pub held: HeldRef,
}

/// What this Mac holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeldListResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: HeldListResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeldListResponseData {
    pub entries: Vec<HeldEntry>,
    /// The last commands dropped, newest last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notices: Option<Vec<HeldNotice>>,
}

/// The held command is gone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeldCancelResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: HeldCancelResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldCancelResponseData {
    pub cancelled: bool,
    /// True when the command was already sent, so there was nothing to cancel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivered: Option<bool>,
    /// True when the Mac is sending the command right now and the result isn't known yet, so it can't be cancelled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_flight: Option<bool>,
}

/// The waiting command will be sent in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeldConfirmResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: HeldConfirmResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeldConfirmResponseData {
    /// False when no waiting command has that id.
    pub confirmed: bool,
}

/// What this Mac holds changed. Sent only to a connection that subscribed with held: true.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeldChangedEvent {
    pub event: String,
    pub entries: Vec<HeldEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notices: Option<Vec<HeldNotice>>,
}

/// A machine of the cluster, for the phone's Machines popup. Online or not, Can Be Master or not.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterMachine {
    /// The node's id.
    pub id: String,
    /// The name to show.
    pub name: String,
    pub online: bool,
    /// False: the machine only controls jobs, it is listed but can't be picked.
    pub can_be_master: bool,
    /// True when the machine's own readiness checks pass.
    pub ready: bool,
    /// Wall time in milliseconds since 1970 of the newest snapshot set the machine holds; absent when it holds none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_at: Option<i64>,
    /// canBeMaster, ready and a set: sessions continue there from setAt.
    pub can_resume: bool,
}

/// Additive: the machines a phone can pick when no primary is reachable. An older Mac answers invalid, and the phone hides the popup. Paired phone only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClusterMachinesRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
}

/// Additive: move the primary to a machine now, when the old primary can't be reached. Handled on the Mac the phone reached and never held or relayed. Needs the Mac to be allowed to act.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClusterPromoteRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The machine's id, from cluster.machines.
    pub node: String,
    /// True after the person saw the text of an earlier needsConfirm answer and chose Move Anyway.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<bool>,
}

/// The machines of the cluster this Mac knows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClusterMachinesResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: ClusterMachinesResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClusterMachinesResponseData {
    pub machines: Vec<ClusterMachine>,
}

/// What the promote did. One of step, relayed or needsConfirm.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClusterPromoteResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: ClusterPromoteResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterPromoteResponseData {
    /// Where the promote is; it goes on after this answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    /// True when the old primary was reachable through another machine: nothing moved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relayed: Option<bool>,
    /// With relayed: the words to show, such as m5 is reachable through m1; nothing moved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The risk the person must accept first; ask again with confirmed true to go on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs_confirm: Option<String>,
}

/// A work item of the maintainer bots, as the board draws it. Every field but id may be missing; a title the Mac built from typed fields stands in for a proposal's own words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkItem {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The parent item's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// bug, feature, docs or chore.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// The board group: waiting_for_you, blocked, review, building, planning, queued, parked, proposed, done or closed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The bot that holds the item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<String>,
    /// agent, issue or app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<i64>,
    /// True after a stop; the Mac's app resumes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<bool>,
    /// When a parked item returns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until_ms: Option<i64>,
    /// The issue and the pull request, as references.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub links: Option<WorkItemLinks>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<WorkItemChildrenItem>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_ms: Option<i64>,
    /// When the item entered its state, in ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
    /// Tasks done and in all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tasks: Option<WorkItemTasks>,
    /// The task being done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    /// Only a build item has it, and only work.get sends it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<WorkProgress>,
    /// The item's draft pull request. work.get only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<WorkPr>,
    /// The item's checks. work.get only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<WorkCheckCounts>,
    /// True when work.proof has a proof for the item. work.get only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proof_ready: Option<bool>,
}

/// The issue and the pull request, as references.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkItemLinks {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<String>,
}

/// A child item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkItemChildrenItem {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<String>,
}

/// Tasks done and in all.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkItemTasks {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
}

/// One task of an item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkTask {
    pub n: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// todo, doing, done or skipped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

/// One line of an item's log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkLogLine {
    pub n: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// The consent card behind it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<i64>,
}

/// A note on an item. A steering note's text never reaches a phone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkNote {
    pub n: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<i64>,
    /// The bot it is for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub for_bot: Option<String>,
    /// The run that used it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// An output a bot kept. Its text is read with output.get.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkOutput {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trust: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_ms: Option<i64>,
}

/// The state of the bots on the Mac.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkBots {
    /// The Bots switch.
    pub enabled: bool,
    /// Items waiting for the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_max: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parked_until: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub week_share: Option<f64>,
}

/// The board: the work items of the Mac, newest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkListRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub states: Option<Vec<String>>,
    /// At most 200.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<i64>,
    /// The next value of the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
}

/// One item with its tasks, notes and log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkGetRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The item's id.
    pub item_id: String,
    /// Only log lines after this number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<i64>,
    /// Log lines, at most 200.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<i64>,
}

/// Leaves a note for an item's next step. Needs the Mac to be allowed to act. A repeated key acts once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkSteerRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    pub item_id: String,
    /// At most 2000 characters.
    pub text: String,
    /// next, or a bot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub for_bot: Option<String>,
    /// Names the request; a repeat answers the first reply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// Approves, rejects, parks or retries an item. Needs the Mac to be allowed to act.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkDecideRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    pub item_id: String,
    /// approve, reject, park or retry.
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// Ends the running step of an item, a project's items or all. The state stays; the item is held until the Mac's app resumes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkStopRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// The outputs bots kept, for an item, a bot or a project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkOutputsRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
}

/// The text of one output, cut to 64 KB. An output from outside data is refused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputGetRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    pub output_id: String,
}

/// The board's items.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkListResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: WorkListResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkListResponseData {
    pub items: Vec<WorkItem>,
    /// Pass as before for the next page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bots: Option<WorkBots>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale: Option<bool>,
}

/// One item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkGetResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: WorkGetResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkGetResponseData {
    pub item: WorkItem,
    pub tasks: Vec<WorkTask>,
    pub events: Vec<WorkLogLine>,
    pub notes: Vec<WorkNote>,
    pub has_more: bool,
}

/// Whether the note was taken.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkSteerResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: WorkSteerResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkSteerResponseData {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noted: Option<bool>,
    /// The note's number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n: Option<i64>,
    /// True when the note waits for the user on the Mac.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<bool>,
}

/// The item's state after the decision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkDecideResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: WorkDecideResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkDecideResponseData {
    pub state: String,
    /// Where the Mac opens the new-issue form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form_url: Option<String>,
    /// True when the decision waits for the user on the Mac.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<bool>,
}

/// How many items were stopped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkStopResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: WorkStopResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkStopResponseData {
    pub stopped: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<bool>,
}

/// The outputs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkOutputsResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: WorkOutputsResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkOutputsResponseData {
    pub outputs: Vec<WorkOutput>,
    pub has_more: bool,
}

/// The output's text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputGetResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: OutputGetResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputGetResponseData {
    pub text: String,
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<WorkOutput>,
}

/// The proof of a build item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkProofRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The item's id.
    pub item_id: String,
}

/// The proof of the item. An older Mac answers invalid; so does one with no proof for the item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkProofResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: WorkProofResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkProofResponseData {
    pub proof: WorkProof,
}

/// A draft pull request of a build item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkPr {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<i64>,
    /// A https://github.com link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<bool>,
}

/// How many checks passed, failed and run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkCheckCounts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passed: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running: Option<i64>,
}

/// How far a build item is: its counters, pull request and checks. Built by the Mac from typed fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkProgress {
    /// The board group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// The build step: writing, checking_repro, checking, preparing, fixing, step_up, reviewing, re_reviewing, publishing, ci, ready, limit, budget, wip, no_machine, low_disk, low_memory, slow_here, leftover, vault_off, needs_network, unsaved, ci_red, too_big, protected, repro_unclear or review_split. A word the phone doesn't know is shown as no step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempt: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writer_runs: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_ups: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix_rounds: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_rounds: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ci_rounds: Option<i64>,
    /// Time spent in checks, in ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub units: Option<f64>,
    /// The branch's head commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<WorkPr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<WorkCheckCounts>,
    /// When a parked item returns, in ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parked_until: Option<i64>,
    /// The share of the week's limit used, from 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub week_share: Option<f64>,
}

/// The proof of a build item: what the checks, the review and the zone found. Built by the Mac from typed fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkProof {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<i64>,
    /// The spec the work answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<WorkProofSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commits: Option<Vec<WorkProofCommitsItem>>,
    /// The new test on main and on the branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repro: Option<WorkProofRepro>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<Vec<WorkProofChecksItem>>,
    /// The protected-files check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<WorkProofZone>,
    /// The size of the change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<WorkProofScope>,
    /// The review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<WorkProofReview>,
    /// Who wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writer: Option<WorkProofWriter>,
    /// What it cost.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<WorkProofCost>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outputs: Option<Vec<String>>,
}

/// The spec the work answered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkProofSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

/// A commit of the branch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkProofCommitsItem {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha: Option<String>,
    /// test, fix, review_fix or ci_fix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
}

/// The new test on main and on the branch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkProofRepro {
    /// The test on main.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main: Option<WorkProofReproMain>,
    /// The test on the branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<WorkProofReproBranch>,
}

/// The test on main.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkProofReproMain {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha: Option<String>,
    /// pass, fail, skip or timeout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<String>,
}

/// The test on the branch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkProofReproBranch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha: Option<String>,
    /// pass, fail, skip or timeout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<String>,
}

/// One check.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkProofChecksItem {
    /// repro_main, repro_branch, full, docs, flutter or self_test.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// pass, fail, skip or timeout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<String>,
}

/// The protected-files check.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkProofZone {
    /// pass, fail, skip or timeout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protected: Option<Vec<String>>,
}

/// The size of the change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkProofScope {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<i64>,
}

/// The review.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkProofReview {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// merge or changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rounds: Option<i64>,
    /// Findings left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub findings: Option<WorkProofReviewFindings>,
}

/// Findings left.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkProofReviewFindings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub must: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub should: Option<i64>,
}

/// Who wrote it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkProofWriter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runs: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_up: Option<bool>,
}

/// What it cost.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkProofCost {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub units: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<i64>,
}

/// What a bot's grant card asks you to allow, as typed fields. The phone builds the lines in its own words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxGrant {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paths: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commands: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<bool>,
    /// push, draft_pr, ready, issue, child, label, unlabel or comment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publish: Option<Vec<String>>,
    /// True when the bot may run checks on your machines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<bool>,
    /// The model that writes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writer: Option<InboxGrantWriter>,
    /// The stronger model it may step up to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_up: Option<InboxGrantStepUp>,
    /// When the grant ends, in ms. Zero or missing means it does not end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
}

/// The model that writes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InboxGrantWriter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

/// The stronger model it may step up to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InboxGrantStepUp {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

/// What a Verifier card would post on GitHub, as typed fields: the phone shows them read only, and Send posts exactly this.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InboxVerdict {
    /// owner/repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// The issue's number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<i64>,
    /// The issue's page on GitHub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// duplicate, reproduced, not_reproduced, needs_details, fits or no_fit; a phone shows an outcome it doesn't know as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    /// collaborator or stranger: who wrote the issue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trust: Option<String>,
    /// high when code checked the evidence, else low.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<String>,
    /// The comment text Send posts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// The part of the comment that may be changed: the duplicate's number, the test's name, the missing details or the reason. bots.verdictEdit replaces only this part; the rest of the comment stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<String>,
    /// The issue Status Send moves it to; missing when it stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// The label Send adds; missing when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// True when Send closes the issue as not planned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closes: Option<bool>,
    /// True when the comment's slot may be changed before Send: on the Mac, or from the phone with bots.verdictEdit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editable: Option<bool>,
}

/// Stops every personal bot's running turn on this Mac. Needs only the bridge, like work.stop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotsStopAllRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// How many turns were stopped. An older Mac answers invalid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotsStopAllResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: BotsStopAllResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotsStopAllResponseData {
    pub stopped: i64,
}

/// One line the bot remembers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotMemoryEntry {
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub core: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
}

/// One ended conversation or routine run the bot remembers, newest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotEpisode {
    pub id: String,
    pub when: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turns: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marks: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
}

/// What a personal bot remembers: its memory lines and its episodes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotsMemoryRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The personal bot's name.
    pub bot: String,
    /// The bot's organization; Personal when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
}

/// The bot's memory. An older Mac answers invalid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotsMemoryResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: BotsMemoryResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotsMemoryResponseData {
    pub bot: String,
    pub entries: Vec<BotMemoryEntry>,
    pub episodes: Vec<BotEpisode>,
}

/// One step of a bot's journal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotJournalStep {
    pub at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<String>,
    pub step: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// One day of a personal bot's journal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotsJournalRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The personal bot's name.
    pub bot: String,
    /// The bot's organization; Personal when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
    /// YYYY-MM-DD; today when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day: Option<String>,
}

/// The day's steps and the days kept. An older Mac answers invalid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotsJournalResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: BotsJournalResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotsJournalResponseData {
    pub bot: String,
    pub day: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<Vec<String>>,
    pub steps: Vec<BotJournalStep>,
}

/// One Vault entry a personal bot may use through one connector. Never a value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotSecretRule {
    /// The Vault entry's name.
    pub entry: String,
    /// notion or gmail.
    pub connector: String,
    /// personal, bot (the bot owns it) or organization.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// When the use ends, ms since the epoch. Left out when it lasts until revoked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<f64>,
    /// The last use, ms since the epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_use: Option<f64>,
    #[serde(default)]
    pub uses_this_week: i64,
    /// Only in turns the owner started.
    #[serde(default)]
    pub owner_turns_only: bool,
    /// A run that read outside text used it.
    #[serde(default)]
    pub tainted: bool,
}

/// The Vault entries a personal bot may use, with who owns each and how it was used. Read only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotsSecretsRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The personal bot's name.
    pub bot: String,
    /// The bot's organization; Personal when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
}

/// The bot's secret rules. An older Mac answers invalid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotsSecretsResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: BotsSecretsResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotsSecretsResponseData {
    pub bot: String,
    pub rules: Vec<BotSecretRule>,
    /// Entries the bot owns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owned: Option<Vec<String>>,
}

/// Ends a personal bot's use of one Vault entry, or of all of them when entry is left out, and stops its connectors. Needs only the bridge, like bots.stopAll; written to remote-log.jsonl.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotsSecretsRevokeRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The personal bot's name.
    pub bot: String,
    /// The Vault entry; all of the bot's entries when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    /// The bot's organization; Personal when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// How many uses ended. An older Mac answers invalid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotsSecretsRevokeResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: BotsSecretsRevokeResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotsSecretsRevokeResponseData {
    pub revoked: i64,
}

/// What a media item is. A value the phone doesn't know is shown as a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MediaKind {
    #[serde(rename = "image")]
    Image,
    #[serde(rename = "audio")]
    Audio,
    #[serde(rename = "video")]
    Video,
    #[serde(rename = "file")]
    File,
    #[serde(other)]
    Unknown,
}

/// Additive. A media item a personal bot made or received. Only this description travels in the chat; the bytes come from media.thumb and media.get.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaRef {
    pub id: String,
    pub kind: MediaKind,
    /// Read from the bytes, never from the name.
    pub mime: String,
    /// Bytes of the original.
    pub size: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    /// Absent when the item has no thumbnail; the phone shows an icon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb_id: Option<String>,
    pub name: String,
    /// Made by a generator. Shown as a label on the tile.
    #[serde(default)]
    pub ai_generated: bool,
    /// The personal bot that keeps the item, for media.thumb and media.get. Added with turn media; older Macs leave it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
}

/// A personal bot's media, newest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaListRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The personal bot's name.
    pub bot: String,
    /// The bot's organization; Personal when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<MediaKind>,
}

/// The bot's media and its storage. An older Mac answers invalid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaListResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: MediaListResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaListResponseData {
    pub bot: String,
    pub items: Vec<MediaRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_bytes: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<i64>,
}

/// A media item's thumbnail, whole.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaThumbRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The personal bot's name.
    pub bot: String,
    /// The bot's organization; Personal when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
    pub media_id: String,
    /// 256 or 1024; the smallest when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<i64>,
}

/// The thumbnail as base64 WebP. An older Mac answers invalid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaThumbResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: MediaThumbResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaThumbResponseData {
    pub media_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<i64>,
    pub mime: String,
    /// Base64.
    pub data: String,
}

/// A part of a media item's bytes. Ask again from the next offset to resume.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaGetRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The personal bot's name.
    pub bot: String,
    /// The bot's organization; Personal when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
    pub media_id: String,
    #[serde(default)]
    pub offset: i64,
    /// At most 262144.
    pub length: i64,
}

/// The part, the total size and the SHA-256 of the whole item, so the phone resumes and checks. An older Mac answers invalid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaGetResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: MediaGetResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaGetResponseData {
    pub media_id: String,
    pub offset: i64,
    pub total: i64,
    pub sha256: String,
    pub eof: bool,
    /// Base64.
    pub data: String,
}

/// The thing the action changes: kind mail (to, cc, subject, body), table (columns, rows) or text (text).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotActionPayload {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cc: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub columns: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<Vec<Vec<String>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// An advisory judge from another model family on a routine draft.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotActionVerdict {
    pub judge: String,
    pub family: String,
    pub issues: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<Vec<String>>,
}

/// One action of a personal bot: a card that waits for the owner, or a draft.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotActionCard {
    pub id: String,
    pub tool: String,
    /// read, read_private, read_untrusted, write_own, draft, send, destroy, generate or spend.
    pub action_class: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<BotActionPayload>,
    /// The hash of the payload shown. Send it back as expectedSha256 with an answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload_sha256: Option<String>,
    /// owner, routine, agent, child or outside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initiator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tainted: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<BotActionVerdict>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judged: Option<bool>,
    /// pending, draft, sending, sent, denied, failed or expired.
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<i64>,
}

/// A personal bot's open action cards and drafts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotsActionsRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The personal bot's name.
    pub bot: String,
    /// The bot's organization; Personal when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
}

/// The bot's open actions. An older Mac answers invalid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotsActionsResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: BotsActionsResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotsActionsResponseData {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actions: Option<Vec<BotActionCard>>,
}

/// The owner answers an action card. The phone answers only allow_once, edit or deny; the Mac refuses allow_chat from the phone, so it never sets a grant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotsActionDecideRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The personal bot's name.
    pub bot: String,
    /// The bot's organization; Personal when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
    pub action_id: String,
    pub answer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<BotActionPayload>,
    /// The payloadSha256 of the card the owner read. An allow without it, or with an older one, is refused as stale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_sha256: Option<String>,
}

/// The action after the answer. An older Mac answers invalid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotsActionDecideResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: BotsActionDecideResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotsActionDecideResponseData {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<BotActionCard>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<bool>,
}

/// The owner changes the slot of an open Verifier card's comment (InboxVerdict.slot) before Send. Only the paired phone may; the card is raised again with the new text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotsVerdictEditRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub op: String,
    /// The Inbox item id of the card.
    pub item_id: String,
    /// The new slot text; the Mac keeps the rest of the comment and refuses text it can't put in.
    pub text: String,
}

/// The text was saved on the card. An older Mac answers invalid with No such op.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotsVerdictEditResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub ok: bool,
    /// The answer.
    pub data: BotsVerdictEditResponseData,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotsVerdictEditResponseData {
    pub ok: bool,
}

fn round<T: DeserializeOwned + Serialize>(value: &Value) -> Result<Value, serde_json::Error> {
    let typed: T = serde_json::from_value(value.clone())?;
    serde_json::to_value(typed)
}

/// Parses `value` as the type named `name` and writes it back. `None` when the schema has no such type.
pub fn roundtrip(name: &str, value: &Value) -> Option<Result<Value, serde_json::Error>> {
    Some(match name {
        "Subagent" => round::<Subagent>(value),
        "PromptQuestion" => round::<PromptQuestion>(value),
        "Prompt" => round::<Prompt>(value),
        "SessionBot" => round::<SessionBot>(value),
        "SessionGate" => round::<SessionGate>(value),
        "Takeover" => round::<Takeover>(value),
        "SessionNode" => round::<SessionNode>(value),
        "LastMessage" => round::<LastMessage>(value),
        "Limit" => round::<Limit>(value),
        "Facts" => round::<Facts>(value),
        "Session" => round::<Session>(value),
        "SessionAccount" => round::<SessionAccount>(value),
        "Image" => round::<Image>(value),
        "ToolStep" => round::<ToolStep>(value),
        "ChatMessage" => round::<ChatMessage>(value),
        "Command" => round::<Command>(value),
        "VizMessage" => round::<VizMessage>(value),
        "VizFailure" => round::<VizFailure>(value),
        "FlowCall" => round::<FlowCall>(value),
        "FlowTurn" => round::<FlowTurn>(value),
        "FlowFile" => round::<FlowFile>(value),
        "FlowSpec" => round::<FlowSpec>(value),
        "DiagramBlock" => round::<DiagramBlock>(value),
        "DiagramSpec" => round::<DiagramSpec>(value),
        "EntityFile" => round::<EntityFile>(value),
        "EntityTable" => round::<EntityTable>(value),
        "EntityLink" => round::<EntityLink>(value),
        "EntitySpec" => round::<EntitySpec>(value),
        "UsagePoint" => round::<UsagePoint>(value),
        "UsageTotals" => round::<UsageTotals>(value),
        "ChartCount" => round::<ChartCount>(value),
        "ModelCount" => round::<ModelCount>(value),
        "ChartSpec" => round::<ChartSpec>(value),
        "VizSpec" => round::<VizSpec>(value),
        "InboxAction" => round::<InboxAction>(value),
        "InboxItem" => round::<InboxItem>(value),
        "HelloRequest" => round::<HelloRequest>(value),
        "PairRequest" => round::<PairRequest>(value),
        "PingRequest" => round::<PingRequest>(value),
        "SessionsListRequest" => round::<SessionsListRequest>(value),
        "ChatGetRequest" => round::<ChatGetRequest>(value),
        "VizGetRequest" => round::<VizGetRequest>(value),
        "WebSnapshotRequest" => round::<WebSnapshotRequest>(value),
        "SessionMessageRequest" => round::<SessionMessageRequest>(value),
        "SessionSendNowRequest" => round::<SessionSendNowRequest>(value),
        "SessionCommandRequest" => round::<SessionCommandRequest>(value),
        "SessionImageBeginRequest" => round::<SessionImageBeginRequest>(value),
        "SessionImageChunkRequest" => round::<SessionImageChunkRequest>(value),
        "SessionImageEndRequest" => round::<SessionImageEndRequest>(value),
        "CommandsListRequest" => round::<CommandsListRequest>(value),
        "PromptAnswerRequest" => round::<PromptAnswerRequest>(value),
        "SessionNewRequest" => round::<SessionNewRequest>(value),
        "ChatImageRequest" => round::<ChatImageRequest>(value),
        "SessionTakeoverRequest" => round::<SessionTakeoverRequest>(value),
        "ProjectsRecentRequest" => round::<ProjectsRecentRequest>(value),
        "SubscribeRequest" => round::<SubscribeRequest>(value),
        "UnsubscribeRequest" => round::<UnsubscribeRequest>(value),
        "InboxListRequest" => round::<InboxListRequest>(value),
        "InboxAnswerRequest" => round::<InboxAnswerRequest>(value),
        "HelloResponse" => round::<HelloResponse>(value),
        "PairResponse" => round::<PairResponse>(value),
        "PingResponse" => round::<PingResponse>(value),
        "SessionsListResponse" => round::<SessionsListResponse>(value),
        "ChatGetResponse" => round::<ChatGetResponse>(value),
        "VizGetResponse" => round::<VizGetResponse>(value),
        "WebSnapshotResponse" => round::<WebSnapshotResponse>(value),
        "ChatImageResponse" => round::<ChatImageResponse>(value),
        "SentResponse" => round::<SentResponse>(value),
        "SessionMessageResponse" => round::<SessionMessageResponse>(value),
        "SessionSendNowResponse" => round::<SessionSendNowResponse>(value),
        "SessionCommandResponse" => round::<SessionCommandResponse>(value),
        "SessionImageEndResponse" => round::<SessionImageEndResponse>(value),
        "SessionImageBeginResponse" => round::<SessionImageBeginResponse>(value),
        "SessionImageChunkResponse" => round::<SessionImageChunkResponse>(value),
        "CommandsListResponse" => round::<CommandsListResponse>(value),
        "PromptAnswerResponse" => round::<PromptAnswerResponse>(value),
        "SessionNewResponse" => round::<SessionNewResponse>(value),
        "SessionTakeoverResponse" => round::<SessionTakeoverResponse>(value),
        "ProjectsRecentResponse" => round::<ProjectsRecentResponse>(value),
        "SubscribeResponse" => round::<SubscribeResponse>(value),
        "UnsubscribeResponse" => round::<UnsubscribeResponse>(value),
        "InboxListResponse" => round::<InboxListResponse>(value),
        "InboxAnswerResponse" => round::<InboxAnswerResponse>(value),
        "ErrorResponse" => round::<ErrorResponse>(value),
        "SessionsEvent" => round::<SessionsEvent>(value),
        "PromptEvent" => round::<PromptEvent>(value),
        "PromptResolvedEvent" => round::<PromptResolvedEvent>(value),
        "ChatEvent" => round::<ChatEvent>(value),
        "OpenEvent" => round::<OpenEvent>(value),
        "InboxEvent" => round::<InboxEvent>(value),
        "InboxRemovedEvent" => round::<InboxRemovedEvent>(value),
        "ClusterNode" => round::<ClusterNode>(value),
        "HelloCluster" => round::<HelloCluster>(value),
        "HeldRef" => round::<HeldRef>(value),
        "HeldEntry" => round::<HeldEntry>(value),
        "HeldNotice" => round::<HeldNotice>(value),
        "HeldListRequest" => round::<HeldListRequest>(value),
        "HeldCancelRequest" => round::<HeldCancelRequest>(value),
        "HeldConfirmRequest" => round::<HeldConfirmRequest>(value),
        "HeldResponse" => round::<HeldResponse>(value),
        "HeldListResponse" => round::<HeldListResponse>(value),
        "HeldCancelResponse" => round::<HeldCancelResponse>(value),
        "HeldConfirmResponse" => round::<HeldConfirmResponse>(value),
        "HeldChangedEvent" => round::<HeldChangedEvent>(value),
        "ClusterMachine" => round::<ClusterMachine>(value),
        "ClusterMachinesRequest" => round::<ClusterMachinesRequest>(value),
        "ClusterPromoteRequest" => round::<ClusterPromoteRequest>(value),
        "ClusterMachinesResponse" => round::<ClusterMachinesResponse>(value),
        "ClusterPromoteResponse" => round::<ClusterPromoteResponse>(value),
        "WorkItem" => round::<WorkItem>(value),
        "WorkTask" => round::<WorkTask>(value),
        "WorkLogLine" => round::<WorkLogLine>(value),
        "WorkNote" => round::<WorkNote>(value),
        "WorkOutput" => round::<WorkOutput>(value),
        "WorkBots" => round::<WorkBots>(value),
        "WorkListRequest" => round::<WorkListRequest>(value),
        "WorkGetRequest" => round::<WorkGetRequest>(value),
        "WorkSteerRequest" => round::<WorkSteerRequest>(value),
        "WorkDecideRequest" => round::<WorkDecideRequest>(value),
        "WorkStopRequest" => round::<WorkStopRequest>(value),
        "WorkOutputsRequest" => round::<WorkOutputsRequest>(value),
        "OutputGetRequest" => round::<OutputGetRequest>(value),
        "WorkListResponse" => round::<WorkListResponse>(value),
        "WorkGetResponse" => round::<WorkGetResponse>(value),
        "WorkSteerResponse" => round::<WorkSteerResponse>(value),
        "WorkDecideResponse" => round::<WorkDecideResponse>(value),
        "WorkStopResponse" => round::<WorkStopResponse>(value),
        "WorkOutputsResponse" => round::<WorkOutputsResponse>(value),
        "OutputGetResponse" => round::<OutputGetResponse>(value),
        "WorkProofRequest" => round::<WorkProofRequest>(value),
        "WorkProofResponse" => round::<WorkProofResponse>(value),
        "WorkPr" => round::<WorkPr>(value),
        "WorkCheckCounts" => round::<WorkCheckCounts>(value),
        "WorkProgress" => round::<WorkProgress>(value),
        "WorkProof" => round::<WorkProof>(value),
        "InboxGrant" => round::<InboxGrant>(value),
        "InboxVerdict" => round::<InboxVerdict>(value),
        "BotsStopAllRequest" => round::<BotsStopAllRequest>(value),
        "BotsStopAllResponse" => round::<BotsStopAllResponse>(value),
        "BotMemoryEntry" => round::<BotMemoryEntry>(value),
        "BotEpisode" => round::<BotEpisode>(value),
        "BotsMemoryRequest" => round::<BotsMemoryRequest>(value),
        "BotsMemoryResponse" => round::<BotsMemoryResponse>(value),
        "BotJournalStep" => round::<BotJournalStep>(value),
        "BotsJournalRequest" => round::<BotsJournalRequest>(value),
        "BotsJournalResponse" => round::<BotsJournalResponse>(value),
        "BotSecretRule" => round::<BotSecretRule>(value),
        "BotsSecretsRequest" => round::<BotsSecretsRequest>(value),
        "BotsSecretsResponse" => round::<BotsSecretsResponse>(value),
        "BotsSecretsRevokeRequest" => round::<BotsSecretsRevokeRequest>(value),
        "BotsSecretsRevokeResponse" => round::<BotsSecretsRevokeResponse>(value),
        "MediaRef" => round::<MediaRef>(value),
        "MediaListRequest" => round::<MediaListRequest>(value),
        "MediaListResponse" => round::<MediaListResponse>(value),
        "MediaThumbRequest" => round::<MediaThumbRequest>(value),
        "MediaThumbResponse" => round::<MediaThumbResponse>(value),
        "MediaGetRequest" => round::<MediaGetRequest>(value),
        "MediaGetResponse" => round::<MediaGetResponse>(value),
        "BotActionPayload" => round::<BotActionPayload>(value),
        "BotActionVerdict" => round::<BotActionVerdict>(value),
        "BotActionCard" => round::<BotActionCard>(value),
        "BotsActionsRequest" => round::<BotsActionsRequest>(value),
        "BotsActionsResponse" => round::<BotsActionsResponse>(value),
        "BotsActionDecideRequest" => round::<BotsActionDecideRequest>(value),
        "BotsActionDecideResponse" => round::<BotsActionDecideResponse>(value),
        "BotsVerdictEditRequest" => round::<BotsVerdictEditRequest>(value),
        "BotsVerdictEditResponse" => round::<BotsVerdictEditResponse>(value),
        _ => return None,
    })
}
