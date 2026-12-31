// GENERATED CODE - DO NOT MODIFY BY HAND.
// The agentconsole.v1 wire types, from protocol/agentconsole.v1.schema.json by tools/protocol/gen.py.
// Change the schema and run the generator. The app still reads the wire with models.dart.
// ignore_for_file: unused_element

/// A JSON object.
typedef JsonMap = Map<String, Object?>;

Never _fail(String want, Object? got) => throw FormatException('expected $want', got);

String _asString(Object? v) => v is String ? v : _fail('a string', v);

int _asInt(Object? v) => v is int ? v : (v is num && v == v.truncate() ? v.toInt() : _fail('an integer', v));

double _asDouble(Object? v) => v is num ? v.toDouble() : _fail('a number', v);

bool _asBool(Object? v) => v is bool ? v : _fail('a boolean', v);

Object? _asAny(Object? v) => v;

JsonMap _asMap(Object? v) => v is Map<Object?, Object?> ? v.cast<String, Object?>() : _fail('an object', v);

List<T> _asList<T>(Object? v, T Function(Object?) read) =>
    v is List<Object?> ? <T>[for (final Object? item in v) read(item)] : _fail('a list', v);

T _read<T>(JsonMap json, String key, T Function(Object?) read) {
  try {
    return read(json[key]);
  } on FormatException catch (error) {
    throw FormatException('"$key": ${error.message}', error.source);
  }
}

T _need<T>(JsonMap json, String key, T Function(Object?) read) {
  if (!json.containsKey(key)) throw FormatException('missing "$key"', json);
  return _read(json, key, read);
}

T? _maybe<T>(JsonMap json, String key, T Function(Object?) read) {
  if (json[key] == null) return null;
  return _read(json, key, read);
}

/// Why the Mac refused a request.
enum ErrorCode {
  unauthorized('unauthorized'),
  notFound('not_found'),
  viewOnly('view_only'),
  invalid('invalid'),
  busy('busy'),
  notReachable('not_reachable'),
  internal('internal'),
  primaryUnreachable('primary_unreachable'),
  unknown('unknown');

  const ErrorCode(this.wire);

  /// The value on the wire.
  final String wire;

  /// The case for a wire value; [unknown] for one this version does not know.
  static ErrorCode parse(String raw) {
    for (final ErrorCode value in ErrorCode.values) {
      if (value.wire == raw) return value;
    }
    return ErrorCode.unknown;
  }
}

/// What the session is doing.
enum SessionState {
  needsInput('needsInput'),
  running('running'),
  done('done'),
  exited('exited'),
  unknown('unknown');

  const SessionState(this.wire);

  /// The value on the wire.
  final String wire;

  /// The case for a wire value; [unknown] for one this version does not know.
  static SessionState parse(String raw) {
    for (final SessionState value in SessionState.values) {
      if (value.wire == raw) return value;
    }
    return SessionState.unknown;
  }
}

/// How the Mac can reach a session: its own pty (console), a background job (job), or not at all (viewOnly).
enum SessionControl {
  console('console'),
  job('job'),
  viewOnly('viewOnly'),
  unknown('unknown');

  const SessionControl(this.wire);

  /// The value on the wire.
  final String wire;

  /// The case for a wire value; [unknown] for one this version does not know.
  static SessionControl parse(String raw) {
    for (final SessionControl value in SessionControl.values) {
      if (value.wire == raw) return value;
    }
    return SessionControl.unknown;
  }
}

/// Who wrote a chat message. Tool calls of one step arrive as one tools message.
enum ChatRole {
  user('user'),
  assistant('assistant'),
  tools('tools'),
  unknown('unknown');

  const ChatRole(this.wire);

  /// The value on the wire.
  final String wire;

  /// The case for a wire value; [unknown] for one this version does not know.
  static ChatRole parse(String raw) {
    for (final ChatRole value in ChatRole.values) {
      if (value.wire == raw) return value;
    }
    return ChatRole.unknown;
  }
}

/// A `!` shell command (text is the command, output what it printed) or the notice that the conversation was compacted. Absent for a normal message.
enum ChatKind {
  shell('shell'),
  compaction('compaction'),
  unknown('unknown');

  const ChatKind(this.wire);

  /// The value on the wire.
  final String wire;

  /// The case for a wire value; [unknown] for one this version does not know.
  static ChatKind parse(String raw) {
    for (final ChatKind value in ChatKind.values) {
      if (value.wire == raw) return value;
    }
    return ChatKind.unknown;
  }
}

/// A permission (allow or deny) or a question with options.
enum PromptKind {
  permission('permission'),
  question('question'),
  unknown('unknown');

  const PromptKind(this.wire);

  /// The value on the wire.
  final String wire;

  /// The case for a wire value; [unknown] for one this version does not know.
  static PromptKind parse(String raw) {
    for (final PromptKind value in PromptKind.values) {
      if (value.wire == raw) return value;
    }
    return PromptKind.unknown;
  }
}

/// Whether the subagent is still working.
enum SubagentState {
  running('running'),
  done('done'),
  unknown('unknown');

  const SubagentState(this.wire);

  /// The value on the wire.
  final String wire;

  /// The case for a wire value; [unknown] for one this version does not know.
  static SubagentState parse(String raw) {
    for (final SubagentState value in SubagentState.values) {
      if (value.wire == raw) return value;
    }
    return SubagentState.unknown;
  }
}

/// Where a chat picture came from.
enum ImageOrigin {
  user('user'),
  toolResult('toolResult'),
  file('file'),
  unknown('unknown');

  const ImageOrigin(this.wire);

  /// The value on the wire.
  final String wire;

  /// The case for a wire value; [unknown] for one this version does not know.
  static ImageOrigin parse(String raw) {
    for (final ImageOrigin value in ImageOrigin.values) {
      if (value.wire == raw) return value;
    }
    return ImageOrigin.unknown;
  }
}

/// Which tab of the viz bundle a spec fills.
enum VizKind {
  flow('flow'),
  diagram('diagram'),
  entity('entity'),
  chart('chart'),
  unknown('unknown');

  const VizKind(this.wire);

  /// The value on the wire.
  final String wire;

  /// The case for a wire value; [unknown] for one this version does not know.
  static VizKind parse(String raw) {
    for (final VizKind value in VizKind.values) {
      if (value.wire == raw) return value;
    }
    return VizKind.unknown;
  }
}

/// A subagent a session started.
class Subagent {
  const Subagent({
    required this.id,
    required this.type,
    required this.description,
    required this.model,
    required this.depth,
    this.finished = false,
    required this.state,
    required this.lastActivity,
  });

  factory Subagent.fromJson(JsonMap json) => Subagent(
    id: _need(json, 'id', _asString),
    type: _need(json, 'type', _asString),
    description: _need(json, 'description', _asString),
    model: _need(json, 'model', _asString),
    depth: _need(json, 'depth', _asInt),
    finished: _maybe(json, 'finished', _asBool) ?? false,
    state: _need(json, 'state', (Object? v) => SubagentState.parse(_asString(v))),
    lastActivity: _need(json, 'lastActivity', _asDouble),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    'type': type,
    'description': description,
    'model': model,
    'depth': depth,
    'finished': finished,
    'state': state.wire,
    'lastActivity': lastActivity,
  };

  final String id;

  /// The agent type, for example Explore.
  final String type;
  final String description;
  final String model;

  /// 1 for a subagent of the session, 2 for one of its subagents.
  final int depth;
  final bool finished;
  final SubagentState state;

  /// Milliseconds since 1970-01-01 UTC.
  final double lastActivity;
}

/// One question of an AskUserQuestion prompt.
class PromptQuestion {
  const PromptQuestion({
    required this.header,
    required this.question,
    required this.options,
    required this.multiSelect,
  });

  factory PromptQuestion.fromJson(JsonMap json) => PromptQuestion(
    header: _need(json, 'header', _asString),
    question: _need(json, 'question', _asString),
    options: _need(json, 'options', (Object? v) => _asList<String>(v, _asString)),
    multiSelect: _need(json, 'multiSelect', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'header': header,
    'question': question,
    'options': options,
    'multiSelect': multiSelect,
  };

  final String header;
  final String question;
  final List<String> options;
  final bool multiSelect;
}

/// A question or permission a hook on the Mac is waiting on.
class Prompt {
  const Prompt({
    required this.requestId,
    required this.sessionId,
    required this.kind,
    required this.toolName,
    required this.summary,
    required this.questions,
    required this.created,
  });

  factory Prompt.fromJson(JsonMap json) => Prompt(
    requestId: _need(json, 'requestId', _asString),
    sessionId: _need(json, 'sessionId', _asString),
    kind: _need(json, 'kind', (Object? v) => PromptKind.parse(_asString(v))),
    toolName: _need(json, 'toolName', _asString),
    summary: _need(json, 'summary', _asString),
    questions: _need(json, 'questions', (Object? v) => _asList<PromptQuestion>(v, (Object? e) => PromptQuestion.fromJson(_asMap(e)))),
    created: _need(json, 'created', _asDouble),
  );

  JsonMap toJson() => <String, Object?>{
    'requestId': requestId,
    'sessionId': sessionId,
    'kind': kind.wire,
    'toolName': toolName,
    'summary': summary,
    'questions': <Object?>[for (final PromptQuestion e in questions) e.toJson()],
    'created': created,
  };

  final String requestId;
  final String sessionId;
  final PromptKind kind;
  final String toolName;
  final String summary;

  /// Empty for a permission.
  final List<PromptQuestion> questions;

  /// Milliseconds since 1970-01-01 UTC.
  final double created;
}

/// The personal bot a session belongs to, with how the phone draws it. Sent only on a bot's session. Additive: an older Mac sends none, an older phone ignores it and lists the session as before.
class SessionBot {
  const SessionBot({
    required this.name,
    this.title,
    this.avatar,
    this.colour,
    this.paused = false,
  });

  factory SessionBot.fromJson(JsonMap json) => SessionBot(
    name: _need(json, 'name', _asString),
    title: _maybe(json, 'title', _asString),
    avatar: _maybe(json, 'avatar', _asString),
    colour: _maybe(json, 'colour', _asString),
    paused: _maybe(json, 'paused', _asBool) ?? false,
  );

  JsonMap toJson() => <String, Object?>{
    'name': name,
    if (title != null) 'title': title,
    if (avatar != null) 'avatar': avatar,
    if (colour != null) 'colour': colour,
    'paused': paused,
  };

  /// The bot's name, its id in the store.
  final String name;

  /// The name shown to the user.
  final String? title;

  /// One emoji or up to two letters from the soul.
  final String? avatar;

  /// A #rrggbb colour from the soul.
  final String? colour;
  final bool paused;
}

/// The last answer of Gate on Stop for this session: the project's fast checks run when the agent ends a turn. Sent only when the project has the gate on and it answered. Additive: an older Mac sends none, an older phone ignores it.
class SessionGate {
  const SessionGate({
    required this.verdict,
    this.reason,
    this.attempts = 0,
    this.at,
  });

  factory SessionGate.fromJson(JsonMap json) => SessionGate(
    verdict: _need(json, 'verdict', _asString),
    reason: _maybe(json, 'reason', _asString),
    attempts: _maybe(json, 'attempts', _asInt) ?? 0,
    at: _maybe(json, 'at', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'verdict': verdict,
    if (reason != null) 'reason': reason,
    'attempts': attempts,
    if (at != null) 'at': at,
  };

  /// pass, block (the checks failed and the agent was sent back) or gave_up (they failed maxRetries times; an Inbox card asks the user).
  final String verdict;

  /// A short summary of the failing checks, when not pass.
  final String? reason;

  /// Failed attempts in this turn chain.
  final int attempts;

  /// When the gate answered, ISO 8601.
  final String? at;
}

/// Whether the Mac can take a view-only session over. Only on view-only sessions.
class Takeover {
  const Takeover({
    required this.available,
    this.reason,
    this.stoppable = false,
    this.busy = false,
  });

  factory Takeover.fromJson(JsonMap json) => Takeover(
    available: _need(json, 'available', _asBool),
    reason: _maybe(json, 'reason', _asString),
    stoppable: _maybe(json, 'stoppable', _asBool) ?? false,
    busy: _maybe(json, 'busy', _asBool) ?? false,
  );

  JsonMap toJson() => <String, Object?>{
    'available': available,
    if (reason != null) 'reason': reason,
    'stoppable': stoppable,
    'busy': busy,
  };

  /// Can be resumed right now.
  final bool available;

  /// Why not, when it can't.
  final String? reason;

  /// The original is still running but the Mac can stop it (session.takeover with stopOriginal) and resume.
  final bool stoppable;

  /// The original is mid-turn: stopping it interrupts the turn.
  final bool busy;
}

/// Additive: the node a session runs on in a cluster; an older phone ignores it. Absent for the Mac's own sessions.
class SessionNode {
  const SessionNode({
    required this.id,
    required this.name,
    required this.online,
  });

  factory SessionNode.fromJson(JsonMap json) => SessionNode(
    id: _need(json, 'id', _asString),
    name: _need(json, 'name', _asString),
    online: _need(json, 'online', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    'name': name,
    'online': online,
  };

  /// The node's id.
  final String id;

  /// The name to show.
  final String name;

  /// False while the node can't be reached; its sessions stay listed.
  final bool online;
}

/// A cheap marker of Claude's newest reply. A new id means a new reply.
class LastMessage {
  const LastMessage({
    required this.id,
    required this.text,
  });

  factory LastMessage.fromJson(JsonMap json) => LastMessage(
    id: _need(json, 'id', _asString),
    text: _need(json, 'text', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    'text': text,
  };

  final String id;

  /// The first lines of the reply.
  final String text;
}

/// One limit of the account a session runs on, as a percentage used.
class Limit {
  const Limit({
    required this.label,
    required this.percent,
    this.resetsAt,
  });

  factory Limit.fromJson(JsonMap json) => Limit(
    label: _need(json, 'label', _asString),
    percent: _need(json, 'percent', _asDouble),
    resetsAt: _maybe(json, 'resetsAt', _asDouble),
  );

  JsonMap toJson() => <String, Object?>{
    'label': label,
    'percent': percent,
    if (resetsAt != null) 'resetsAt': resetsAt,
  };

  /// For example 5h or Week.
  final String label;
  final double percent;

  /// Milliseconds since 1970-01-01 UTC.
  final double? resetsAt;
}

/// What the chat header shows: the context in use, the model's window and the account's limits.
class Facts {
  const Facts({
    this.contextTokens,
    this.contextWindow,
    this.model,
    this.effort,
    required this.limits,
  });

  factory Facts.fromJson(JsonMap json) => Facts(
    contextTokens: _maybe(json, 'contextTokens', _asInt),
    contextWindow: _maybe(json, 'contextWindow', _asInt),
    model: _maybe(json, 'model', _asString),
    effort: _maybe(json, 'effort', _asString),
    limits: _need(json, 'limits', (Object? v) => _asList<Limit>(v, (Object? e) => Limit.fromJson(_asMap(e)))),
  );

  JsonMap toJson() => <String, Object?>{
    if (contextTokens != null) 'contextTokens': contextTokens,
    if (contextWindow != null) 'contextWindow': contextWindow,
    if (model != null) 'model': model,
    if (effort != null) 'effort': effort,
    'limits': <Object?>[for (final Limit e in limits) e.toJson()],
  };

  final int? contextTokens;

  /// Absent when the window is unknown.
  final int? contextWindow;
  final String? model;

  /// The reasoning effort on the session's latest reply ("high", "xhigh"). Absent when the transcript doesn't say; older Macs never send it.
  final String? effort;
  final List<Limit> limits;
}

/// One session the Mac knows about.
class Session {
  const Session({
    required this.id,
    required this.name,
    required this.project,
    required this.cwd,
    required this.entrypoint,
    required this.state,
    required this.control,
    required this.statusUpdatedAt,
    required this.startedAt,
    required this.lastActivity,
    this.subagents = const <Subagent>[],
    this.pending,
    this.takeover,
    this.activity,
    this.facts,
    this.lastMessage,
    this.tool = 'claude',
    this.node,
    this.folderGone,
    this.compacting,
    this.bot,
    this.gate,
    this.turnFailed,
    this.suggestedReply,
    this.account,
  });

  factory Session.fromJson(JsonMap json) => Session(
    id: _need(json, 'id', _asString),
    name: _need(json, 'name', _asString),
    project: _need(json, 'project', _asString),
    cwd: _need(json, 'cwd', _asString),
    entrypoint: _need(json, 'entrypoint', _asString),
    state: _need(json, 'state', (Object? v) => SessionState.parse(_asString(v))),
    control: _need(json, 'control', (Object? v) => SessionControl.parse(_asString(v))),
    statusUpdatedAt: _need(json, 'statusUpdatedAt', _asDouble),
    startedAt: _need(json, 'startedAt', _asDouble),
    lastActivity: _need(json, 'lastActivity', _asDouble),
    subagents: _maybe(json, 'subagents', (Object? v) => _asList<Subagent>(v, (Object? e) => Subagent.fromJson(_asMap(e)))) ?? const <Subagent>[],
    pending: _maybe(json, 'pending', (Object? v) => Prompt.fromJson(_asMap(v))),
    takeover: _maybe(json, 'takeover', (Object? v) => Takeover.fromJson(_asMap(v))),
    activity: _maybe(json, 'activity', _asString),
    facts: _maybe(json, 'facts', (Object? v) => Facts.fromJson(_asMap(v))),
    lastMessage: _maybe(json, 'lastMessage', (Object? v) => LastMessage.fromJson(_asMap(v))),
    tool: _maybe(json, 'tool', _asString) ?? 'claude',
    node: _maybe(json, 'node', (Object? v) => SessionNode.fromJson(_asMap(v))),
    folderGone: _maybe(json, 'folderGone', _asBool),
    compacting: _maybe(json, 'compacting', _asBool),
    bot: _maybe(json, 'bot', (Object? v) => SessionBot.fromJson(_asMap(v))),
    gate: _maybe(json, 'gate', (Object? v) => SessionGate.fromJson(_asMap(v))),
    turnFailed: _maybe(json, 'turnFailed', _asString),
    suggestedReply: _maybe(json, 'suggestedReply', _asString),
    account: _maybe(json, 'account', (Object? v) => SessionAccount.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    'name': name,
    'project': project,
    'cwd': cwd,
    'entrypoint': entrypoint,
    'state': state.wire,
    'control': control.wire,
    'statusUpdatedAt': statusUpdatedAt,
    'startedAt': startedAt,
    'lastActivity': lastActivity,
    'subagents': <Object?>[for (final Subagent e in subagents) e.toJson()],
    if (pending != null) 'pending': pending!.toJson(),
    if (takeover != null) 'takeover': takeover!.toJson(),
    if (activity != null) 'activity': activity,
    if (facts != null) 'facts': facts!.toJson(),
    if (lastMessage != null) 'lastMessage': lastMessage!.toJson(),
    'tool': tool,
    if (node != null) 'node': node!.toJson(),
    if (folderGone != null) 'folderGone': folderGone,
    if (compacting != null) 'compacting': compacting,
    if (bot != null) 'bot': bot!.toJson(),
    if (gate != null) 'gate': gate!.toJson(),
    if (turnFailed != null) 'turnFailed': turnFailed,
    if (suggestedReply != null) 'suggestedReply': suggestedReply,
    if (account != null) 'account': account!.toJson(),
  };

  final String id;
  final String name;

  /// Last path component of cwd.
  final String project;
  final String cwd;

  /// cli, desktop, job, sdk, or the raw entrypoint the session reported.
  final String entrypoint;
  final SessionState state;
  final SessionControl control;

  /// Milliseconds since 1970-01-01 UTC.
  final double statusUpdatedAt;

  /// Milliseconds since 1970-01-01 UTC.
  final double startedAt;

  /// Milliseconds since 1970-01-01 UTC.
  final double lastActivity;
  final List<Subagent> subagents;
  final Prompt? pending;
  final Takeover? takeover;

  /// What a working session is doing, for example Editing main.swift.
  final String? activity;
  final Facts? facts;
  final LastMessage? lastMessage;

  /// claude, codex, agy or notchling (a Notchling Agent session: the phone lists and reads it, and it is view only until the Mac can answer it). Additive: an older Mac sends none, an older phone ignores it.
  final String tool;
  final SessionNode? node;

  /// True when the session's folder (cwd) no longer exists on the Mac that owns the session, so it cannot be replied to or resumed. Sent only when true. Additive: an older Mac sends none (read as false), an older phone ignores it.
  final bool? folderGone;

  /// True while a Notchling Agent session's conversation is being compacted. The state stays done: no turn runs, so there is no finished turn to announce. Sent only when true. Additive: an older Mac sends none (read as false), an older phone ignores it.
  final bool? compacting;
  final SessionBot? bot;
  final SessionGate? gate;

  /// Why the session's last turn failed, secrets masked. Sent until the next turn starts, and never for a turn the user stopped. The phone says it under the chat unless the chat already shows it. Additive: an older Mac sends none, an older phone ignores it.
  final String? turnFailed;

  /// The next prompt Claude Code suggests for an idle background job, as it shows in the job's input box. Sent only while the job is idle and has one. The phone shows it as grey text in an empty reply box and takes it on a tap; it is never sent by itself. Additive: an older Mac sends none, an older phone ignores it.
  final String? suggestedReply;

  /// The saved account pinned to this session, when it has one instead of following the active account. Additive: an older Mac sends none, an older phone ignores it.
  final SessionAccount? account;
}

/// A saved account pinned to a session, with its opaque id and masked label (never a raw account id or email).
class SessionAccount {
  const SessionAccount({
    required this.id,
    required this.label,
  });

  factory SessionAccount.fromJson(JsonMap json) => SessionAccount(
    id: _need(json, 'id', _asString),
    label: _need(json, 'label', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    'label': label,
  };

  final String id;
  final String label;
}

/// A picture a chat message refers to. Only this description travels in the chat; the bytes come from chat.image.
class Image {
  const Image({
    required this.id,
    required this.mediaType,
    this.width,
    this.height,
    required this.origin,
    this.bytes = 0,
  });

  factory Image.fromJson(JsonMap json) => Image(
    id: _need(json, 'id', _asString),
    mediaType: _need(json, 'mediaType', _asString),
    width: _maybe(json, 'width', _asInt),
    height: _maybe(json, 'height', _asInt),
    origin: _need(json, 'origin', (Object? v) => ImageOrigin.parse(_asString(v))),
    bytes: _maybe(json, 'bytes', _asInt) ?? 0,
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    'mediaType': mediaType,
    if (width != null) 'width': width,
    if (height != null) 'height': height,
    'origin': origin.wire,
    'bytes': bytes,
  };

  final String id;
  final String mediaType;
  final int? width;
  final int? height;
  final ImageOrigin origin;

  /// Size of the original.
  final int bytes;
}

/// One tool call inside a tools message.
class ToolStep {
  const ToolStep({
    required this.name,
    required this.summary,
    this.output,
    this.path,
    this.diff,
  });

  factory ToolStep.fromJson(JsonMap json) => ToolStep(
    name: _need(json, 'name', _asString),
    summary: _need(json, 'summary', _asString),
    output: _maybe(json, 'output', _asString),
    path: _maybe(json, 'path', _asString),
    diff: _maybe(json, 'diff', (Object? v) => _asList<String>(v, _asString)),
  );

  JsonMap toJson() => <String, Object?>{
    'name': name,
    'summary': summary,
    if (output != null) 'output': output,
    if (path != null) 'path': path,
    if (diff != null) 'diff': diff,
  };

  final String name;
  final String summary;
  final String? output;
  final String? path;

  /// One string per row: "+added", "-removed", " context". Absent when there is no diff.
  final List<String>? diff;
}

/// One message of a conversation.
class ChatMessage {
  const ChatMessage({
    required this.id,
    required this.role,
    required this.text,
    required this.time,
    this.toolSummary,
    this.queued = false,
    this.images = const <Image>[],
    this.kind,
    this.steps,
    this.output,
    this.pastes,
    this.media,
  });

  factory ChatMessage.fromJson(JsonMap json) => ChatMessage(
    id: _need(json, 'id', _asString),
    role: _need(json, 'role', (Object? v) => ChatRole.parse(_asString(v))),
    text: _need(json, 'text', _asString),
    time: _need(json, 'time', _asDouble),
    toolSummary: _maybe(json, 'toolSummary', _asString),
    queued: _maybe(json, 'queued', _asBool) ?? false,
    images: _maybe(json, 'images', (Object? v) => _asList<Image>(v, (Object? e) => Image.fromJson(_asMap(e)))) ?? const <Image>[],
    kind: _maybe(json, 'kind', (Object? v) => ChatKind.parse(_asString(v))),
    steps: _maybe(json, 'steps', (Object? v) => _asList<ToolStep>(v, (Object? e) => ToolStep.fromJson(_asMap(e)))),
    output: _maybe(json, 'output', _asString),
    pastes: _maybe(json, 'pastes', (Object? v) => _asList<String>(v, _asString)),
    media: _maybe(json, 'media', (Object? v) => _asList<MediaRef>(v, (Object? e) => MediaRef.fromJson(_asMap(e)))),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    'role': role.wire,
    'text': text,
    'time': time,
    if (toolSummary != null) 'toolSummary': toolSummary,
    'queued': queued,
    'images': <Object?>[for (final Image e in images) e.toJson()],
    if (kind != null) 'kind': kind!.wire,
    if (steps != null) 'steps': <Object?>[for (final ToolStep e in steps!) e.toJson()],
    if (output != null) 'output': output,
    if (pastes != null) 'pastes': pastes,
    if (media != null) 'media': <Object?>[for (final MediaRef e in media!) e.toJson()],
  };

  final String id;
  final ChatRole role;
  final String text;

  /// Milliseconds since 1970-01-01 UTC.
  final double time;

  /// On tools messages: for example Read 2 files, ran 1 shell command.
  final String? toolSummary;

  /// Sent while the agent was working and not yet taken by it.
  final bool queued;
  final List<Image> images;
  final ChatKind? kind;

  /// On tools messages: the calls with input, output and diff. Absent when there are none.
  final List<ToolStep>? steps;

  /// On shell messages: what the command printed.
  final String? output;

  /// Additive. On user messages: the full text of each pasted block, in the order of the [Pasted text] placeholders in text. Absent when there are none or the message was cut to fit.
  final List<String>? pastes;

  /// Additive. On a personal bot's messages: the media the message carries. Absent when there are none; an older phone shows the text alone.
  final List<MediaRef>? media;
}

/// A slash command a session can run.
class Command {
  const Command({
    required this.name,
    required this.description,
    this.argumentHint,
    this.route,
    this.routeWithValue,
    this.source,
    this.available,
  });

  factory Command.fromJson(JsonMap json) => Command(
    name: _need(json, 'name', _asString),
    description: _need(json, 'description', _asString),
    argumentHint: _maybe(json, 'argumentHint', _asString),
    route: _maybe(json, 'route', _asString),
    routeWithValue: _maybe(json, 'routeWithValue', _asString),
    source: _maybe(json, 'source', _asString),
    available: _maybe(json, 'available', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'name': name,
    'description': description,
    if (argumentHint != null) 'argumentHint': argumentHint,
    if (route != null) 'route': route,
    if (routeWithValue != null) 'routeWithValue': routeWithValue,
    if (source != null) 'source': source,
    if (available != null) 'available': available,
  };

  /// Without the leading slash.
  final String name;
  final String description;
  final String? argumentHint;

  /// Where the command goes: message, terminal, option, app or compact.
  final String? route;

  /// Where the command goes when given a value, if different from route.
  final String? routeWithValue;

  /// Where the command came from: built_in, custom, plugin or session.
  final String? source;

  /// Whether the command can run in this session right now.
  final bool? available;
}

/// An empty-state message.
class VizMessage {
  const VizMessage({
    required this.title,
    this.detail,
  });

  factory VizMessage.fromJson(JsonMap json) => VizMessage(
    title: _need(json, 'title', _asString),
    detail: _maybe(json, 'detail', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'title': title,
    if (detail != null) 'detail': detail,
  };

  final String title;
  final String? detail;
}

/// Why a spec could not be built.
class VizFailure {
  const VizFailure({
    required this.title,
    required this.message,
    this.source,
  });

  factory VizFailure.fromJson(JsonMap json) => VizFailure(
    title: _need(json, 'title', _asString),
    message: _need(json, 'message', _asString),
    source: _maybe(json, 'source', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'title': title,
    'message': message,
    if (source != null) 'source': source,
  };

  final String title;
  final String message;
  final String? source;
}

/// One tool call in a flow.
class FlowCall {
  const FlowCall({
    required this.tool,
    required this.target,
    required this.subagent,
    required this.edit,
    this.time,
  });

  factory FlowCall.fromJson(JsonMap json) => FlowCall(
    tool: _need(json, 'tool', _asString),
    target: _need(json, 'target', _asString),
    subagent: _need(json, 'subagent', _asBool),
    edit: _need(json, 'edit', _asBool),
    time: _maybe(json, 'time', _asDouble),
  );

  JsonMap toJson() => <String, Object?>{
    'tool': tool,
    'target': target,
    'subagent': subagent,
    'edit': edit,
    if (time != null) 'time': time,
  };

  final String tool;
  final String target;
  final bool subagent;
  final bool edit;

  /// Milliseconds since 1970-01-01 UTC.
  final double? time;
}

/// One user turn with its calls.
class FlowTurn {
  const FlowTurn({
    required this.index,
    required this.prompt,
    required this.calls,
  });

  factory FlowTurn.fromJson(JsonMap json) => FlowTurn(
    index: _need(json, 'index', _asInt),
    prompt: _need(json, 'prompt', _asString),
    calls: _need(json, 'calls', (Object? v) => _asList<FlowCall>(v, (Object? e) => FlowCall.fromJson(_asMap(e)))),
  );

  JsonMap toJson() => <String, Object?>{
    'index': index,
    'prompt': prompt,
    'calls': <Object?>[for (final FlowCall e in calls) e.toJson()],
  };

  final int index;
  final String prompt;
  final List<FlowCall> calls;
}

/// A file the session touched.
class FlowFile {
  const FlowFile({
    required this.path,
    required this.name,
    required this.count,
  });

  factory FlowFile.fromJson(JsonMap json) => FlowFile(
    path: _need(json, 'path', _asString),
    name: _need(json, 'name', _asString),
    count: _need(json, 'count', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'path': path,
    'name': name,
    'count': count,
  };

  final String path;
  final String name;
  final int count;
}

/// The flow tab: what the session did.
class FlowSpec {
  const FlowSpec({
    this.branch,
    this.diffStat,
    required this.files,
    required this.turns,
    required this.totalCalls,
  });

  factory FlowSpec.fromJson(JsonMap json) => FlowSpec(
    branch: _maybe(json, 'branch', _asString),
    diffStat: _maybe(json, 'diffStat', _asString),
    files: _need(json, 'files', (Object? v) => _asList<FlowFile>(v, (Object? e) => FlowFile.fromJson(_asMap(e)))),
    turns: _need(json, 'turns', (Object? v) => _asList<FlowTurn>(v, (Object? e) => FlowTurn.fromJson(_asMap(e)))),
    totalCalls: _need(json, 'totalCalls', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    if (branch != null) 'branch': branch,
    if (diffStat != null) 'diffStat': diffStat,
    'files': <Object?>[for (final FlowFile e in files) e.toJson()],
    'turns': <Object?>[for (final FlowTurn e in turns) e.toJson()],
    'totalCalls': totalCalls,
  };

  final String? branch;
  final String? diffStat;
  final List<FlowFile> files;
  final List<FlowTurn> turns;
  final int totalCalls;
}

/// A diagram the conversation produced.
class DiagramBlock {
  const DiagramBlock({
    required this.id,
    required this.label,
    required this.source,
    required this.origin,
    this.time,
  });

  factory DiagramBlock.fromJson(JsonMap json) => DiagramBlock(
    id: _need(json, 'id', _asString),
    label: _need(json, 'label', _asString),
    source: _need(json, 'source', _asString),
    origin: _need(json, 'origin', _asString),
    time: _maybe(json, 'time', _asDouble),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    'label': label,
    'source': source,
    'origin': origin,
    if (time != null) 'time': time,
  };

  final String id;
  final String label;

  /// Mermaid source.
  final String source;
  final String origin;

  /// Milliseconds since 1970-01-01 UTC.
  final double? time;
}

/// The diagram tab.
class DiagramSpec {
  const DiagramSpec({
    required this.blocks,
  });

  factory DiagramSpec.fromJson(JsonMap json) => DiagramSpec(
    blocks: _need(json, 'blocks', (Object? v) => _asList<DiagramBlock>(v, (Object? e) => DiagramBlock.fromJson(_asMap(e)))),
  );

  JsonMap toJson() => <String, Object?>{
    'blocks': <Object?>[for (final DiagramBlock e in blocks) e.toJson()],
  };

  /// Newest first.
  final List<DiagramBlock> blocks;
}

/// A schema file.
class EntityFile {
  const EntityFile({
    required this.path,
    required this.tables,
  });

  factory EntityFile.fromJson(JsonMap json) => EntityFile(
    path: _need(json, 'path', _asString),
    tables: _need(json, 'tables', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'path': path,
    'tables': tables,
  };

  final String path;
  final int tables;
}

/// A table of the entity diagram.
class EntityTable {
  const EntityTable({
    required this.id,
    required this.name,
    required this.columns,
  });

  factory EntityTable.fromJson(JsonMap json) => EntityTable(
    id: _need(json, 'id', _asString),
    name: _need(json, 'name', _asString),
    columns: _need(json, 'columns', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    'name': name,
    'columns': columns,
  };

  /// Identifier as drawn in the diagram.
  final String id;
  final String name;
  final int columns;
}

/// A relation between tables, in the order of the diagram's lines.
class EntityLink {
  const EntityLink({
    required this.from,
    required this.to,
    required this.inferred,
  });

  factory EntityLink.fromJson(JsonMap json) => EntityLink(
    from: _need(json, 'from', _asString),
    to: _need(json, 'to', _asString),
    inferred: _need(json, 'inferred', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'from': from,
    'to': to,
    'inferred': inferred,
  };

  final String from;
  final String to;
  final bool inferred;
}

/// The entity tab: a database schema as a Mermaid ER diagram.
class EntitySpec {
  const EntitySpec({
    required this.mermaid,
    required this.tables,
    required this.links,
    required this.files,
    required this.tableCount,
    required this.relationCount,
    required this.inferredCount,
    required this.warnings,
  });

  factory EntitySpec.fromJson(JsonMap json) => EntitySpec(
    mermaid: _need(json, 'mermaid', _asString),
    tables: _need(json, 'tables', (Object? v) => _asList<EntityTable>(v, (Object? e) => EntityTable.fromJson(_asMap(e)))),
    links: _need(json, 'links', (Object? v) => _asList<EntityLink>(v, (Object? e) => EntityLink.fromJson(_asMap(e)))),
    files: _need(json, 'files', (Object? v) => _asList<EntityFile>(v, (Object? e) => EntityFile.fromJson(_asMap(e)))),
    tableCount: _need(json, 'tableCount', _asInt),
    relationCount: _need(json, 'relationCount', _asInt),
    inferredCount: _need(json, 'inferredCount', _asInt),
    warnings: _need(json, 'warnings', (Object? v) => _asList<String>(v, _asString)),
  );

  JsonMap toJson() => <String, Object?>{
    'mermaid': mermaid,
    'tables': <Object?>[for (final EntityTable e in tables) e.toJson()],
    'links': <Object?>[for (final EntityLink e in links) e.toJson()],
    'files': <Object?>[for (final EntityFile e in files) e.toJson()],
    'tableCount': tableCount,
    'relationCount': relationCount,
    'inferredCount': inferredCount,
    'warnings': warnings,
  };

  final String mermaid;
  final List<EntityTable> tables;
  final List<EntityLink> links;
  final List<EntityFile> files;
  final int tableCount;
  final int relationCount;
  final int inferredCount;
  final List<String> warnings;
}

/// Token use at one moment.
class UsagePoint {
  const UsagePoint({
    required this.time,
    required this.input,
    required this.output,
    required this.cacheCreation,
    required this.cacheRead,
  });

  factory UsagePoint.fromJson(JsonMap json) => UsagePoint(
    time: _need(json, 'time', _asDouble),
    input: _need(json, 'input', _asInt),
    output: _need(json, 'output', _asInt),
    cacheCreation: _need(json, 'cacheCreation', _asInt),
    cacheRead: _need(json, 'cacheRead', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'time': time,
    'input': input,
    'output': output,
    'cacheCreation': cacheCreation,
    'cacheRead': cacheRead,
  };

  /// Milliseconds since 1970-01-01 UTC.
  final double time;
  final int input;
  final int output;
  final int cacheCreation;
  final int cacheRead;
}

/// Token use over the session.
class UsageTotals {
  const UsageTotals({
    required this.input,
    required this.output,
    required this.cacheCreation,
    required this.cacheRead,
  });

  factory UsageTotals.fromJson(JsonMap json) => UsageTotals(
    input: _need(json, 'input', _asInt),
    output: _need(json, 'output', _asInt),
    cacheCreation: _need(json, 'cacheCreation', _asInt),
    cacheRead: _need(json, 'cacheRead', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'input': input,
    'output': output,
    'cacheCreation': cacheCreation,
    'cacheRead': cacheRead,
  };

  final int input;
  final int output;
  final int cacheCreation;
  final int cacheRead;
}

/// How often a tool ran.
class ChartCount {
  const ChartCount({
    required this.name,
    required this.count,
  });

  factory ChartCount.fromJson(JsonMap json) => ChartCount(
    name: _need(json, 'name', _asString),
    count: _need(json, 'count', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'name': name,
    'count': count,
  };

  final String name;
  final int count;
}

/// How many requests a model served.
class ModelCount {
  const ModelCount({
    required this.model,
    required this.count,
  });

  factory ModelCount.fromJson(JsonMap json) => ModelCount(
    model: _need(json, 'model', _asString),
    count: _need(json, 'count', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'model': model,
    'count': count,
  };

  final String model;
  final int count;
}

/// The chart tab.
class ChartSpec {
  const ChartSpec({
    required this.tokens,
    required this.totals,
    required this.tools,
    required this.models,
  });

  factory ChartSpec.fromJson(JsonMap json) => ChartSpec(
    tokens: _need(json, 'tokens', (Object? v) => _asList<UsagePoint>(v, (Object? e) => UsagePoint.fromJson(_asMap(e)))),
    totals: _need(json, 'totals', (Object? v) => UsageTotals.fromJson(_asMap(v))),
    tools: _need(json, 'tools', (Object? v) => _asList<ChartCount>(v, (Object? e) => ChartCount.fromJson(_asMap(e)))),
    models: _need(json, 'models', (Object? v) => _asList<ModelCount>(v, (Object? e) => ModelCount.fromJson(_asMap(e)))),
  );

  JsonMap toJson() => <String, Object?>{
    'tokens': <Object?>[for (final UsagePoint e in tokens) e.toJson()],
    'totals': totals.toJson(),
    'tools': <Object?>[for (final ChartCount e in tools) e.toJson()],
    'models': <Object?>[for (final ModelCount e in models) e.toJson()],
  };

  final List<UsagePoint> tokens;
  final UsageTotals totals;
  final List<ChartCount> tools;
  final List<ModelCount> models;
}

/// What the shared viz bundle renders for one tab. Only the field named by kind is filled, unless empty or error says why not.
class VizSpec {
  const VizSpec({
    required this.kind,
    this.empty,
    this.error,
    this.flow,
    this.diagram,
    this.entity,
    this.chart,
  });

  factory VizSpec.fromJson(JsonMap json) => VizSpec(
    kind: _need(json, 'kind', (Object? v) => VizKind.parse(_asString(v))),
    empty: _maybe(json, 'empty', (Object? v) => VizMessage.fromJson(_asMap(v))),
    error: _maybe(json, 'error', (Object? v) => VizFailure.fromJson(_asMap(v))),
    flow: _maybe(json, 'flow', (Object? v) => FlowSpec.fromJson(_asMap(v))),
    diagram: _maybe(json, 'diagram', (Object? v) => DiagramSpec.fromJson(_asMap(v))),
    entity: _maybe(json, 'entity', (Object? v) => EntitySpec.fromJson(_asMap(v))),
    chart: _maybe(json, 'chart', (Object? v) => ChartSpec.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    'kind': kind.wire,
    if (empty != null) 'empty': empty!.toJson(),
    if (error != null) 'error': error!.toJson(),
    if (flow != null) 'flow': flow!.toJson(),
    if (diagram != null) 'diagram': diagram!.toJson(),
    if (entity != null) 'entity': entity!.toJson(),
    if (chart != null) 'chart': chart!.toJson(),
  };

  final VizKind kind;
  final VizMessage? empty;
  final VizFailure? error;
  final FlowSpec? flow;
  final DiagramSpec? diagram;
  final EntitySpec? entity;
  final ChartSpec? chart;
}

/// One button an inbox item offers.
class InboxAction {
  const InboxAction({
    required this.id,
    required this.label,
    required this.primary,
  });

  factory InboxAction.fromJson(JsonMap json) => InboxAction(
    id: _need(json, 'id', _asString),
    label: _need(json, 'label', _asString),
    primary: _need(json, 'primary', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    'label': label,
    'primary': primary,
  };

  /// One of allow, allow_once, allow_always, deny, continue, cancel, done, open, and, from a cluster, move_here, move_anyway, take_back, keep, wait_for and continue_here, and, for a question an agent asks, choice_1 to choice_6, one per choice. open is for the Mac only: the phone shows it disabled and the Mac refuses it. move_here, move_anyway, take_back and continue_here change where sessions run, so a phone asks before it answers with one.
  final String id;
  final String label;

  /// The main button of the item.
  final bool primary;
}

/// One notification the Mac's inbox holds.
class InboxItem {
  const InboxItem({
    required this.id,
    required this.kind,
    required this.title,
    required this.detail,
    this.source,
    required this.createdMs,
    this.expiresMs,
    this.closedMs,
    required this.actions,
    required this.state,
    this.answer,
    this.answeredBy,
    required this.seen,
    this.needsYou,
    this.blocking,
    this.waitingSince,
    this.waiter,
    this.alertActions,
    this.note,
    this.outcome,
    this.place,
    this.workItem,
    this.project,
    this.grant,
    this.verdict,
  });

  factory InboxItem.fromJson(JsonMap json) => InboxItem(
    id: _need(json, 'id', _asString),
    kind: _need(json, 'kind', _asString),
    title: _need(json, 'title', _asString),
    detail: _need(json, 'detail', _asString),
    source: _maybe(json, 'source', (Object? v) => InboxItemSource.fromJson(_asMap(v))),
    createdMs: _need(json, 'createdMs', _asInt),
    expiresMs: _maybe(json, 'expiresMs', _asInt),
    closedMs: _maybe(json, 'closedMs', _asInt),
    actions: _need(json, 'actions', (Object? v) => _asList<InboxAction>(v, (Object? e) => InboxAction.fromJson(_asMap(e)))),
    state: _need(json, 'state', _asString),
    answer: _maybe(json, 'answer', _asString),
    answeredBy: _maybe(json, 'answeredBy', _asString),
    seen: _need(json, 'seen', _asBool),
    needsYou: _maybe(json, 'needsYou', _asBool),
    blocking: _maybe(json, 'blocking', _asBool),
    waitingSince: _maybe(json, 'waitingSince', _asInt),
    waiter: _maybe(json, 'waiter', _asString),
    alertActions: _maybe(json, 'alertActions', (Object? v) => _asList<String>(v, _asString)),
    note: _maybe(json, 'note', _asString),
    outcome: _maybe(json, 'outcome', (Object? v) => InboxItemOutcome.fromJson(_asMap(v))),
    place: _maybe(json, 'place', (Object? v) => InboxItemPlace.fromJson(_asMap(v))),
    workItem: _maybe(json, 'workItem', _asString),
    project: _maybe(json, 'project', _asString),
    grant: _maybe(json, 'grant', (Object? v) => InboxGrant.fromJson(_asMap(v))),
    verdict: _maybe(json, 'verdict', (Object? v) => InboxVerdict.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    'kind': kind,
    'title': title,
    'detail': detail,
    if (source != null) 'source': source!.toJson(),
    'createdMs': createdMs,
    if (expiresMs != null) 'expiresMs': expiresMs,
    if (closedMs != null) 'closedMs': closedMs,
    'actions': <Object?>[for (final InboxAction e in actions) e.toJson()],
    'state': state,
    if (answer != null) 'answer': answer,
    if (answeredBy != null) 'answeredBy': answeredBy,
    'seen': seen,
    if (needsYou != null) 'needsYou': needsYou,
    if (blocking != null) 'blocking': blocking,
    if (waitingSince != null) 'waitingSince': waitingSince,
    if (waiter != null) 'waiter': waiter,
    if (alertActions != null) 'alertActions': alertActions,
    if (note != null) 'note': note,
    if (outcome != null) 'outcome': outcome!.toJson(),
    if (place != null) 'place': place!.toJson(),
    if (workItem != null) 'workItem': workItem,
    if (project != null) 'project': project,
    if (grant != null) 'grant': grant!.toJson(),
    if (verdict != null) 'verdict': verdict!.toJson(),
  };

  final String id;

  /// secret_approval, secret_request, limit_notice, action_failed or notice, and, from a cluster, primary_unreachable (and its confirm item, primary-unreachable:N:confirm), no_primary, primary_back and session_waits, for a question an agent asks, question, and, for an agent's request for the user's yes, consent (its actions are by label: allow and deny where a phone may answer, else deny and open); a phone treats a kind it doesn't know as notice.
  final String kind;
  final String title;
  final String detail;

  /// Where the item came from.
  final InboxItemSource? source;
  final int createdMs;

  /// When an open item stops waiting.
  final int? expiresMs;

  /// When the item was answered, expired or withdrawn.
  final int? closedMs;
  final List<InboxAction> actions;

  /// open, answered, expired or withdrawn.
  final String state;

  /// The action id that answered it.
  final String? answer;

  /// mac or phone.
  final String? answeredBy;
  final bool seen;

  /// On an open item: true when it waits for the user and counts in the Inbox number, false when it only informs. Left out by an older Mac and on a closed item; a reader then counts every open item.
  final bool? needsYou;

  /// True while something waits on this item: an agent, a vault request, a cluster step. Live: a Mac does not keep it across a restart.
  final bool? blocking;

  /// When the wait began, in ms. Live, like blocking.
  final int? waitingSince;

  /// What waits: cli, ask, vault or cluster. Live, like blocking.
  final String? waiter;

  /// What a banner, a notch card or a menu may offer, as action names: allow, deny, change, open, reply, dismiss, open_form or cancel. Mac only; actions is what a phone may press.
  final List<String>? alertActions;

  /// The user's note with the answer, at most 300 characters.
  final String? note;

  /// How an answered item ended.
  final InboxItemOutcome? outcome;

  /// Where the item came from, for a person to read.
  final InboxItemPlace? place;

  /// The work item a bots card is about, so the phone can open its room.
  final String? workItem;

  /// The project of that work item.
  final String? project;

  /// The lines of a bot's grant card (a bot_change consent for a grant). It is for reading: a grant is answered on the Mac.
  final InboxGrant? grant;

  /// The Verifier's verdict on a GitHub issue, on its card (a consent with send and discard). An older phone shows the card from title and detail, which hold the same text.
  final InboxVerdict? verdict;
}

/// Where the item came from.
class InboxItemSource {
  const InboxItemSource({
    this.node,
    this.session,
    this.job,
  });

  factory InboxItemSource.fromJson(JsonMap json) => InboxItemSource(
    node: _maybe(json, 'node', _asString),
    session: _maybe(json, 'session', _asString),
    job: _maybe(json, 'job', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (node != null) 'node': node,
    if (session != null) 'session': session,
    if (job != null) 'job': job,
  };

  final String? node;
  final String? session;
  final String? job;
}

/// How an answered item ended.
class InboxItemOutcome {
  const InboxItemOutcome({
    required this.state,
    this.reason,
    required this.atMs,
  });

  factory InboxItemOutcome.fromJson(JsonMap json) => InboxItemOutcome(
    state: _need(json, 'state', _asString),
    reason: _maybe(json, 'reason', _asString),
    atMs: _need(json, 'atMs', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'state': state,
    if (reason != null) 'reason': reason,
    'atMs': atMs,
  };

  /// applying, applied, failed or withdrawn.
  final String state;

  /// Why it failed or was withdrawn, at most 300 characters.
  final String? reason;
  final int atMs;
}

/// Where the item came from, for a person to read.
class InboxItemPlace {
  const InboxItemPlace({
    this.machine,
    this.machineName,
    this.session,
    this.sessionName,
    this.branch,
  });

  factory InboxItemPlace.fromJson(JsonMap json) => InboxItemPlace(
    machine: _maybe(json, 'machine', _asString),
    machineName: _maybe(json, 'machineName', _asString),
    session: _maybe(json, 'session', _asString),
    sessionName: _maybe(json, 'sessionName', _asString),
    branch: _maybe(json, 'branch', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (machine != null) 'machine': machine,
    if (machineName != null) 'machineName': machineName,
    if (session != null) 'session': session,
    if (sessionName != null) 'sessionName': sessionName,
    if (branch != null) 'branch': branch,
  };

  final String? machine;
  final String? machineName;
  final String? session;
  final String? sessionName;
  final String? branch;
}

/// First message on a connection from a paired phone.
class HelloRequest {
  const HelloRequest({
    this.id,
    this.op = 'hello',
    required this.token,
  });

  factory HelloRequest.fromJson(JsonMap json) => HelloRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    token: _need(json, 'token', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'token': token,
  };

  final Object? id;
  final String op;

  /// The device token pair returned.
  final String token;
}

/// First message from a phone that is pairing with the one-time code; the Mac shows its approval sheet.
class PairRequest {
  const PairRequest({
    this.id,
    this.op = 'pair',
    required this.code,
    required this.device,
  });

  factory PairRequest.fromJson(JsonMap json) => PairRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    code: _need(json, 'code', _asString),
    device: _need(json, 'device', (Object? v) => PairRequestDevice.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'code': code,
    'device': device.toJson(),
  };

  final Object? id;
  final String op;

  /// The 8-character one-time code.
  final String code;

  /// The phone.
  final PairRequestDevice device;
}

/// The phone.
class PairRequestDevice {
  const PairRequestDevice({
    required this.name,
    this.platform,
  });

  factory PairRequestDevice.fromJson(JsonMap json) => PairRequestDevice(
    name: _need(json, 'name', _asString),
    platform: _maybe(json, 'platform', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'name': name,
    if (platform != null) 'platform': platform,
  };

  final String name;

  /// ios, android; defaults to unknown.
  final String? platform;
}

/// Keep-alive; answered with the Mac's clock.
class PingRequest {
  const PingRequest({
    this.id,
    this.op = 'ping',
  });

  factory PingRequest.fromJson(JsonMap json) => PingRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
  };

  final Object? id;
  final String op;
}

/// All sessions.
class SessionsListRequest {
  const SessionsListRequest({
    this.id,
    this.op = 'sessions.list',
  });

  factory SessionsListRequest.fromJson(JsonMap json) => SessionsListRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
  };

  final Object? id;
  final String op;
}

/// One page of a conversation: the newest limit messages, or the ones before or after a message.
class ChatGetRequest {
  const ChatGetRequest({
    this.id,
    this.op = 'chat.get',
    required this.sessionId,
    this.subagentId,
    this.limit,
    this.before,
    this.after,
  });

  factory ChatGetRequest.fromJson(JsonMap json) => ChatGetRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    sessionId: _need(json, 'sessionId', _asString),
    subagentId: _maybe(json, 'subagentId', _asString),
    limit: _maybe(json, 'limit', _asInt),
    before: _maybe(json, 'before', _asString),
    after: _maybe(json, 'after', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'sessionId': sessionId,
    if (subagentId != null) 'subagentId': subagentId,
    if (limit != null) 'limit': limit,
    if (before != null) 'before': before,
    if (after != null) 'after': after,
  };

  final Object? id;
  final String op;

  /// The session's id.
  final String sessionId;

  /// Read a subagent's conversation instead.
  final String? subagentId;

  /// 1 to 200, default 50.
  final int? limit;

  /// Id of the oldest message the phone has.
  final String? before;

  /// Id of the newest message the phone has.
  final String? after;
}

/// The viz specs of a session.
class VizGetRequest {
  const VizGetRequest({
    this.id,
    this.op = 'viz.get',
    required this.sessionId,
    this.entity,
  });

  factory VizGetRequest.fromJson(JsonMap json) => VizGetRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    sessionId: _need(json, 'sessionId', _asString),
    entity: _maybe(json, 'entity', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'sessionId': sessionId,
    if (entity != null) 'entity': entity,
  };

  final Object? id;
  final String op;

  /// The session's id.
  final String sessionId;

  /// Also build the entity spec.
  final bool? entity;
}

/// A JPEG of a localhost page. The Mac answers with JSON, then a binary WEB1 frame.
class WebSnapshotRequest {
  const WebSnapshotRequest({
    this.id,
    this.op = 'web.snapshot',
    required this.sessionId,
    this.width,
    this.url,
  });

  factory WebSnapshotRequest.fromJson(JsonMap json) => WebSnapshotRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    sessionId: _need(json, 'sessionId', _asString),
    width: _maybe(json, 'width', _asInt),
    url: _maybe(json, 'url', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'sessionId': sessionId,
    if (width != null) 'width': width,
    if (url != null) 'url': url,
  };

  final Object? id;
  final String op;

  /// The session's id.
  final String sessionId;

  /// 100 to 1200, default 400.
  final int? width;

  /// An http(s) URL on localhost or 127.0.0.1; absent: the session's own web URL.
  final String? url;
}

/// Types a message into a session.
class SessionMessageRequest {
  const SessionMessageRequest({
    this.id,
    this.op = 'session.message',
    required this.sessionId,
    required this.text,
    this.key,
  });

  factory SessionMessageRequest.fromJson(JsonMap json) => SessionMessageRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    sessionId: _need(json, 'sessionId', _asString),
    text: _need(json, 'text', _asString),
    key: _maybe(json, 'key', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'sessionId': sessionId,
    'text': text,
    if (key != null) 'key': key,
  };

  final Object? id;
  final String op;

  /// The session's id.
  final String sessionId;

  /// 1 to 20000 characters.
  final String text;

  /// Additive: one value the phone makes up for each command it sends and repeats unchanged on every retry. A Standby that holds or relays the command uses it to tell a retry of the same command from a different command. Without it, the request id, op and arguments stand in. An older Mac ignores it.
  final String? key;
}

/// Interrupts the running turn so the queued message runs next.
class SessionSendNowRequest {
  const SessionSendNowRequest({
    this.id,
    this.op = 'session.sendNow',
    required this.sessionId,
    this.key,
  });

  factory SessionSendNowRequest.fromJson(JsonMap json) => SessionSendNowRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    sessionId: _need(json, 'sessionId', _asString),
    key: _maybe(json, 'key', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'sessionId': sessionId,
    if (key != null) 'key': key,
  };

  final Object? id;
  final String op;

  /// The session's id.
  final String sessionId;

  /// Additive: one value the phone makes up for each command it sends and repeats unchanged on every retry. A Standby that holds or relays the command uses it to tell a retry of the same command from a different command. Without it, the request id, op and arguments stand in. An older Mac ignores it.
  final String? key;
}

/// Additive: runs an available compact slash command on a session. Refuses options, modes, and any other route. An older Mac refuses it as an unknown op.
class SessionCommandRequest {
  const SessionCommandRequest({
    this.id,
    this.op = 'session.command',
    required this.sessionId,
    required this.command,
    this.key,
  });

  factory SessionCommandRequest.fromJson(JsonMap json) => SessionCommandRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    sessionId: _need(json, 'sessionId', _asString),
    command: _need(json, 'command', _asString),
    key: _maybe(json, 'key', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'sessionId': sessionId,
    'command': command,
    if (key != null) 'key': key,
  };

  final Object? id;
  final String op;

  /// The session's id.
  final String sessionId;

  /// The slash command line, such as /compact or /compact keep the tests.
  final String command;

  /// One value the phone makes up for each command it sends and repeats unchanged on every retry so a retry runs once.
  final String? key;
}

/// Starts a photo upload.
class SessionImageBeginRequest {
  const SessionImageBeginRequest({
    this.id,
    this.op = 'session.image.begin',
    required this.sessionId,
    required this.bytes,
    this.caption,
  });

  factory SessionImageBeginRequest.fromJson(JsonMap json) => SessionImageBeginRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    sessionId: _need(json, 'sessionId', _asString),
    bytes: _need(json, 'bytes', _asInt),
    caption: _maybe(json, 'caption', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'sessionId': sessionId,
    'bytes': bytes,
    if (caption != null) 'caption': caption,
  };

  final Object? id;
  final String op;

  /// The session's id.
  final String sessionId;

  /// Size of the photo, at most 6 MiB.
  final int bytes;
  final String? caption;
}

/// One piece of a photo, in order.
class SessionImageChunkRequest {
  const SessionImageChunkRequest({
    this.id,
    this.op = 'session.image.chunk',
    required this.uploadId,
    required this.seq,
    required this.data,
  });

  factory SessionImageChunkRequest.fromJson(JsonMap json) => SessionImageChunkRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    uploadId: _need(json, 'uploadId', _asString),
    seq: _need(json, 'seq', _asInt),
    data: _need(json, 'data', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'uploadId': uploadId,
    'seq': seq,
    'data': data,
  };

  final Object? id;
  final String op;
  final String uploadId;

  /// 0, 1, 2, ...
  final int seq;

  /// Base64 of at most 96 KiB.
  final String data;
}

/// Finishes a photo upload; its path goes to the session with the caption.
class SessionImageEndRequest {
  const SessionImageEndRequest({
    this.id,
    this.op = 'session.image.end',
    required this.uploadId,
  });

  factory SessionImageEndRequest.fromJson(JsonMap json) => SessionImageEndRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    uploadId: _need(json, 'uploadId', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'uploadId': uploadId,
  };

  final Object? id;
  final String op;
  final String uploadId;
}

/// The slash commands of a session.
class CommandsListRequest {
  const CommandsListRequest({
    this.id,
    this.op = 'commands.list',
    required this.sessionId,
  });

  factory CommandsListRequest.fromJson(JsonMap json) => CommandsListRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    sessionId: _need(json, 'sessionId', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'sessionId': sessionId,
  };

  final Object? id;
  final String op;

  /// The session's id.
  final String sessionId;
}

/// Answers a permission (allow) or a question (choice or text).
class PromptAnswerRequest {
  const PromptAnswerRequest({
    this.id,
    this.op = 'prompt.answer',
    required this.requestId,
    this.allow,
    this.choice,
    this.text,
    this.key,
  });

  factory PromptAnswerRequest.fromJson(JsonMap json) => PromptAnswerRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    requestId: _need(json, 'requestId', _asString),
    allow: _maybe(json, 'allow', _asBool),
    choice: json['choice'],
    text: _maybe(json, 'text', _asString),
    key: _maybe(json, 'key', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'requestId': requestId,
    if (allow != null) 'allow': allow,
    if (choice != null) 'choice': choice,
    if (text != null) 'text': text,
    if (key != null) 'key': key,
  };

  final Object? id;
  final String op;
  final String requestId;

  /// For a permission.
  final bool? allow;

  /// For a question: a 1-based option number or an option label; an array with one entry per question.
  final Object? choice;

  /// A free-text answer to a single question, at most 500 characters.
  final String? text;

  /// Additive: one value the phone makes up for each command it sends and repeats unchanged on every retry. A Standby that holds or relays the command uses it to tell a retry of the same command from a different command. Without it, the request id, op and arguments stand in. An older Mac ignores it.
  final String? key;
}

/// Starts a Claude Code session in a folder inside the Mac's home.
class SessionNewRequest {
  const SessionNewRequest({
    this.id,
    this.op = 'session.new',
    required this.cwd,
    this.model,
    this.modelId,
    this.key,
  });

  factory SessionNewRequest.fromJson(JsonMap json) => SessionNewRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    cwd: _need(json, 'cwd', _asString),
    model: _maybe(json, 'model', _asString),
    modelId: _maybe(json, 'modelId', _asString),
    key: _maybe(json, 'key', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'cwd': cwd,
    if (model != null) 'model': model,
    if (modelId != null) 'modelId': modelId,
    if (key != null) 'key': key,
  };

  final Object? id;
  final String op;

  /// An absolute path.
  final String cwd;

  /// default, opus, sonnet or haiku.
  final String? model;

  /// A model id from the `models` of sessions.list, such as claude-opus-5-5 (a [1m] or date suffix is accepted). Wins over `model` when both are sent; the Mac answers invalid for an id it doesn't list. An older Mac ignores it.
  final String? modelId;

  /// Additive: one value the phone makes up for each command it sends and repeats unchanged on every retry. A Standby that holds or relays the command uses it to tell a retry of the same command from a different command. Without it, the request id, op and arguments stand in. An older Mac ignores it.
  final String? key;
}

/// A JPEG of a picture in the chat. The Mac answers with JSON, then a binary IMG1 frame.
class ChatImageRequest {
  const ChatImageRequest({
    this.id,
    this.op = 'chat.image',
    required this.sessionId,
    required this.imageId,
    this.maxWidth,
  });

  factory ChatImageRequest.fromJson(JsonMap json) => ChatImageRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    sessionId: _need(json, 'sessionId', _asString),
    imageId: _need(json, 'imageId', _asString),
    maxWidth: _maybe(json, 'maxWidth', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'sessionId': sessionId,
    'imageId': imageId,
    if (maxWidth != null) 'maxWidth': maxWidth,
  };

  final Object? id;
  final String op;

  /// The session's id.
  final String sessionId;
  final String imageId;

  /// 64 to 1600, default 800.
  final int? maxWidth;
}

/// Resumes a view-only session in a terminal the Mac owns.
class SessionTakeoverRequest {
  const SessionTakeoverRequest({
    this.id,
    this.op = 'session.takeover',
    required this.sessionId,
    this.stopOriginal,
  });

  factory SessionTakeoverRequest.fromJson(JsonMap json) => SessionTakeoverRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    sessionId: _need(json, 'sessionId', _asString),
    stopOriginal: _maybe(json, 'stopOriginal', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'sessionId': sessionId,
    if (stopOriginal != null) 'stopOriginal': stopOriginal,
  };

  final Object? id;
  final String op;

  /// The session's id.
  final String sessionId;

  /// Stop the original claude process first.
  final bool? stopOriginal;
}

/// Folders sessions ran in recently.
class ProjectsRecentRequest {
  const ProjectsRecentRequest({
    this.id,
    this.op = 'projects.recent',
  });

  factory ProjectsRecentRequest.fromJson(JsonMap json) => ProjectsRecentRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
  };

  final Object? id;
  final String op;
}

/// Replaces what the Mac pushes to this connection.
class SubscribeRequest {
  const SubscribeRequest({
    this.id,
    this.op = 'subscribe',
    this.sessions,
    this.sessionId,
    this.subagentId,
    this.lastMessageId,
    this.phone,
    this.inbox,
    this.held,
  });

  factory SubscribeRequest.fromJson(JsonMap json) => SubscribeRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    sessions: _maybe(json, 'sessions', _asBool),
    sessionId: _maybe(json, 'sessionId', _asString),
    subagentId: _maybe(json, 'subagentId', _asString),
    lastMessageId: _maybe(json, 'lastMessageId', _asString),
    phone: _maybe(json, 'phone', (Object? v) => SubscribeRequestPhone.fromJson(_asMap(v))),
    inbox: _maybe(json, 'inbox', _asBool),
    held: _maybe(json, 'held', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    if (sessions != null) 'sessions': sessions,
    if (sessionId != null) 'sessionId': sessionId,
    if (subagentId != null) 'subagentId': subagentId,
    if (lastMessageId != null) 'lastMessageId': lastMessageId,
    if (phone != null) 'phone': phone!.toJson(),
    if (inbox != null) 'inbox': inbox,
    if (held != null) 'held': held,
  };

  final Object? id;
  final String op;

  /// Push the session list and prompts.
  final bool? sessions;

  /// Push new chat messages of this session.
  final String? sessionId;
  final String? subagentId;

  /// The newest message the phone already has, so the ones after it are pushed.
  final String? lastMessageId;

  /// Stream the Mac's device window as PHN1 frames.
  final SubscribeRequestPhone? phone;

  /// Push the inbox's items, and each one raised, changed or removed after. Absent means no inbox pushes.
  final bool? inbox;

  /// Additive: push held.changed when a command held on this Mac is added, delivered, dropped, cancelled or starts waiting. Absent means no held pushes.
  final bool? held;
}

/// Stream the Mac's device window as PHN1 frames.
class SubscribeRequestPhone {
  const SubscribeRequestPhone({
    this.deviceWindowId,
    this.fps,
    this.width,
  });

  factory SubscribeRequestPhone.fromJson(JsonMap json) => SubscribeRequestPhone(
    deviceWindowId: _maybe(json, 'deviceWindowId', _asInt),
    fps: _maybe(json, 'fps', _asInt),
    width: _maybe(json, 'width', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    if (deviceWindowId != null) 'deviceWindowId': deviceWindowId,
    if (fps != null) 'fps': fps,
    if (width != null) 'width': width,
  };

  final int? deviceWindowId;

  /// 1 to 15, default 10.
  final int? fps;

  /// 100 to 600, default 400.
  final int? width;
}

/// Stops every push.
class UnsubscribeRequest {
  const UnsubscribeRequest({
    this.id,
    this.op = 'unsubscribe',
  });

  factory UnsubscribeRequest.fromJson(JsonMap json) => UnsubscribeRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
  };

  final Object? id;
  final String op;
}

/// The Mac's notification inbox.
class InboxListRequest {
  const InboxListRequest({
    this.id,
    this.op = 'inbox.list',
  });

  factory InboxListRequest.fromJson(JsonMap json) => InboxListRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
  };

  final Object? id;
  final String op;
}

/// Presses one action of an open inbox item. The first answer wins, from the Mac or a phone.
class InboxAnswerRequest {
  const InboxAnswerRequest({
    this.id,
    this.op = 'inbox.answer',
    required this.itemId,
    required this.action,
    this.note,
  });

  factory InboxAnswerRequest.fromJson(JsonMap json) => InboxAnswerRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    itemId: _need(json, 'itemId', _asString),
    action: _need(json, 'action', _asString),
    note: _maybe(json, 'note', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'itemId': itemId,
    'action': action,
    if (note != null) 'note': note,
  };

  final Object? id;
  final String op;

  /// The inbox item's id.
  final String itemId;

  /// An action id the item offers; open is refused.
  final String action;

  /// A note with the answer, at most 300 characters.
  final String? note;
}

/// The connection is authenticated.
class HelloResponse {
  const HelloResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory HelloResponse.fromJson(JsonMap json) => HelloResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => HelloResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final HelloResponseData data;
}

/// The answer.
class HelloResponseData {
  const HelloResponseData({
    required this.device,
    required this.version,
    this.cluster,
  });

  factory HelloResponseData.fromJson(JsonMap json) => HelloResponseData(
    device: _need(json, 'device', (Object? v) => HelloResponseDataDevice.fromJson(_asMap(v))),
    version: _need(json, 'version', _asInt),
    cluster: _maybe(json, 'cluster', (Object? v) => HelloCluster.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    'device': device.toJson(),
    'version': version,
    if (cluster != null) 'cluster': cluster!.toJson(),
  };

  /// The paired phone.
  final HelloResponseDataDevice device;

  /// The bridge wire version, 1.
  final int version;
  final HelloCluster? cluster;
}

/// The paired phone.
class HelloResponseDataDevice {
  const HelloResponseDataDevice({
    required this.id,
    required this.name,
  });

  factory HelloResponseDataDevice.fromJson(JsonMap json) => HelloResponseDataDevice(
    id: _need(json, 'id', _asString),
    name: _need(json, 'name', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    'name': name,
  };

  final String id;
  final String name;
}

/// Paired: the token is shown once.
class PairResponse {
  const PairResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory PairResponse.fromJson(JsonMap json) => PairResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => PairResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final PairResponseData data;
}

/// The answer.
class PairResponseData {
  const PairResponseData({
    required this.token,
    required this.deviceId,
    required this.version,
  });

  factory PairResponseData.fromJson(JsonMap json) => PairResponseData(
    token: _need(json, 'token', _asString),
    deviceId: _need(json, 'deviceId', _asString),
    version: _need(json, 'version', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'token': token,
    'deviceId': deviceId,
    'version': version,
  };

  final String token;
  final String deviceId;
  final int version;
}

/// The Mac's clock.
class PingResponse {
  const PingResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory PingResponse.fromJson(JsonMap json) => PingResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => PingResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final PingResponseData data;
}

/// The answer.
class PingResponseData {
  const PingResponseData({
    required this.time,
  });

  factory PingResponseData.fromJson(JsonMap json) => PingResponseData(
    time: _need(json, 'time', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'time': time,
  };

  /// Milliseconds since 1970.
  final int time;
}

/// All sessions.
class SessionsListResponse {
  const SessionsListResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory SessionsListResponse.fromJson(JsonMap json) => SessionsListResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => SessionsListResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final SessionsListResponseData data;
}

/// The answer.
class SessionsListResponseData {
  const SessionsListResponseData({
    required this.sessions,
    this.models,
    this.stale,
  });

  factory SessionsListResponseData.fromJson(JsonMap json) => SessionsListResponseData(
    sessions: _need(json, 'sessions', (Object? v) => _asList<Session>(v, (Object? e) => Session.fromJson(_asMap(e)))),
    models: _maybe(json, 'models', (Object? v) => _asList<SessionsListResponseDataModelsItem>(v, (Object? e) => SessionsListResponseDataModelsItem.fromJson(_asMap(e)))),
    stale: _maybe(json, 'stale', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'sessions': <Object?>[for (final Session e in sessions) e.toJson()],
    if (models != null) 'models': <Object?>[for (final SessionsListResponseDataModelsItem e in models!) e.toJson()],
    if (stale != null) 'stale': stale,
  };

  final List<Session> sessions;

  /// The Claude models a new session may start on now, current ones only, as the Mac's catalog lists them. Absent from an older Mac; the phone then offers its short names.
  final List<SessionsListResponseDataModelsItem>? models;

  /// Additive: when the answer comes from a copy that may be behind (a Can Be Master Mac that can't reach the primary), the time of that copy, in milliseconds since 1970. Absent for a live answer.
  final int? stale;
}

class SessionsListResponseDataModelsItem {
  const SessionsListResponseDataModelsItem({
    required this.id,
    required this.name,
  });

  factory SessionsListResponseDataModelsItem.fromJson(JsonMap json) => SessionsListResponseDataModelsItem(
    id: _need(json, 'id', _asString),
    name: _need(json, 'name', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    'name': name,
  };

  /// What `modelId` of session.new takes.
  final String id;

  /// The name to show.
  final String name;
}

/// A page of messages, oldest first.
class ChatGetResponse {
  const ChatGetResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory ChatGetResponse.fromJson(JsonMap json) => ChatGetResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => ChatGetResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final ChatGetResponseData data;
}

/// The answer.
class ChatGetResponseData {
  const ChatGetResponseData({
    required this.messages,
    required this.hasMore,
    this.reset,
    this.stale,
  });

  factory ChatGetResponseData.fromJson(JsonMap json) => ChatGetResponseData(
    messages: _need(json, 'messages', (Object? v) => _asList<ChatMessage>(v, (Object? e) => ChatMessage.fromJson(_asMap(e)))),
    hasMore: _need(json, 'hasMore', _asBool),
    reset: _maybe(json, 'reset', _asBool),
    stale: _maybe(json, 'stale', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'messages': <Object?>[for (final ChatMessage e in messages) e.toJson()],
    'hasMore': hasMore,
    if (reset != null) 'reset': reset,
    if (stale != null) 'stale': stale,
  };

  final List<ChatMessage> messages;

  /// There are older messages (before) or newer ones (after).
  final bool hasMore;

  /// The after message is gone; replace what the phone has with this page.
  final bool? reset;

  /// Additive: when the answer comes from a copy that may be behind (a Can Be Master Mac that can't reach the primary), the time of that copy, in milliseconds since 1970. Absent for a live answer.
  final int? stale;
}

/// The viz specs.
class VizGetResponse {
  const VizGetResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory VizGetResponse.fromJson(JsonMap json) => VizGetResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => VizGetResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final VizGetResponseData data;
}

/// The answer.
class VizGetResponseData {
  const VizGetResponseData({
    required this.suggested,
    this.webURL,
    this.webCandidates,
    this.flow,
    this.diagram,
    this.chart,
    this.entity,
  });

  factory VizGetResponseData.fromJson(JsonMap json) => VizGetResponseData(
    suggested: _need(json, 'suggested', _asString),
    webURL: _maybe(json, 'webURL', _asString),
    webCandidates: _maybe(json, 'webCandidates', (Object? v) => _asList<String>(v, _asString)),
    flow: _maybe(json, 'flow', (Object? v) => VizSpec.fromJson(_asMap(v))),
    diagram: _maybe(json, 'diagram', (Object? v) => VizSpec.fromJson(_asMap(v))),
    chart: _maybe(json, 'chart', (Object? v) => VizSpec.fromJson(_asMap(v))),
    entity: _maybe(json, 'entity', (Object? v) => VizSpec.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    'suggested': suggested,
    if (webURL != null) 'webURL': webURL,
    if (webCandidates != null) 'webCandidates': webCandidates,
    if (flow != null) 'flow': flow!.toJson(),
    if (diagram != null) 'diagram': diagram!.toJson(),
    if (chart != null) 'chart': chart!.toJson(),
    if (entity != null) 'entity': entity!.toJson(),
  };

  /// The tab to open first: flow, diagram, entity, chart or web.
  final String suggested;
  final String? webURL;
  final List<String>? webCandidates;
  final VizSpec? flow;
  final VizSpec? diagram;
  final VizSpec? chart;
  final VizSpec? entity;
}

/// A WEB1 binary frame follows with the same request id; then a second answer, SentResponse.
class WebSnapshotResponse {
  const WebSnapshotResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory WebSnapshotResponse.fromJson(JsonMap json) => WebSnapshotResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => WebSnapshotResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final WebSnapshotResponseData data;
}

/// The answer.
class WebSnapshotResponseData {
  const WebSnapshotResponseData({
    this.binary = true,
    required this.bytes,
    this.format = 'jpeg',
    required this.url,
  });

  factory WebSnapshotResponseData.fromJson(JsonMap json) => WebSnapshotResponseData(
    binary: _need(json, 'binary', _asBool),
    bytes: _need(json, 'bytes', _asInt),
    format: _need(json, 'format', _asString),
    url: _need(json, 'url', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'binary': binary,
    'bytes': bytes,
    'format': format,
    'url': url,
  };

  final bool binary;
  final int bytes;
  final String format;
  final String url;
}

/// An IMG1 binary frame follows with the same request id; then a second answer, SentResponse.
class ChatImageResponse {
  const ChatImageResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory ChatImageResponse.fromJson(JsonMap json) => ChatImageResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => ChatImageResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final ChatImageResponseData data;
}

/// The answer.
class ChatImageResponseData {
  const ChatImageResponseData({
    this.binary = true,
    required this.bytes,
    this.format = 'jpeg',
    required this.imageId,
  });

  factory ChatImageResponseData.fromJson(JsonMap json) => ChatImageResponseData(
    binary: _need(json, 'binary', _asBool),
    bytes: _need(json, 'bytes', _asInt),
    format: _need(json, 'format', _asString),
    imageId: _need(json, 'imageId', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'binary': binary,
    'bytes': bytes,
    'format': format,
    'imageId': imageId,
  };

  final bool binary;
  final int bytes;
  final String format;
  final String imageId;
}

/// Done.
class SentResponse {
  const SentResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory SentResponse.fromJson(JsonMap json) => SentResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => SentResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final SentResponseData data;
}

/// The answer.
class SentResponseData {
  const SentResponseData({
    this.sent = true,
    this.relayed,
  });

  factory SentResponseData.fromJson(JsonMap json) => SentResponseData(
    sent: _need(json, 'sent', _asBool),
    relayed: _maybe(json, 'relayed', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'sent': sent,
    if (relayed != null) 'relayed': relayed,
  };

  final bool sent;

  /// Additive: true when a Can Be Master Mac that isn't the primary passed the command on to the primary. Absent otherwise.
  final bool? relayed;
}

/// Done.
typedef SessionMessageResponse = SentResponse;

/// Done.
typedef SessionSendNowResponse = SentResponse;

/// Done.
typedef SessionCommandResponse = SentResponse;

/// Done.
typedef SessionImageEndResponse = SentResponse;

/// The upload id and the piece size to use.
class SessionImageBeginResponse {
  const SessionImageBeginResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory SessionImageBeginResponse.fromJson(JsonMap json) => SessionImageBeginResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => SessionImageBeginResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final SessionImageBeginResponseData data;
}

/// The answer.
class SessionImageBeginResponseData {
  const SessionImageBeginResponseData({
    required this.uploadId,
    required this.chunkBytes,
  });

  factory SessionImageBeginResponseData.fromJson(JsonMap json) => SessionImageBeginResponseData(
    uploadId: _need(json, 'uploadId', _asString),
    chunkBytes: _need(json, 'chunkBytes', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'uploadId': uploadId,
    'chunkBytes': chunkBytes,
  };

  final String uploadId;

  /// Send pieces of at most this many bytes.
  final int chunkBytes;
}

/// The piece was stored.
class SessionImageChunkResponse {
  const SessionImageChunkResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory SessionImageChunkResponse.fromJson(JsonMap json) => SessionImageChunkResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => SessionImageChunkResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final SessionImageChunkResponseData data;
}

/// The answer.
class SessionImageChunkResponseData {
  const SessionImageChunkResponseData({
    required this.received,
  });

  factory SessionImageChunkResponseData.fromJson(JsonMap json) => SessionImageChunkResponseData(
    received: _need(json, 'received', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'received': received,
  };

  /// The sequence number.
  final int received;
}

/// The slash commands.
class CommandsListResponse {
  const CommandsListResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory CommandsListResponse.fromJson(JsonMap json) => CommandsListResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => CommandsListResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final CommandsListResponseData data;
}

/// The answer.
class CommandsListResponseData {
  const CommandsListResponseData({
    required this.commands,
    this.reason,
    this.complete,
  });

  factory CommandsListResponseData.fromJson(JsonMap json) => CommandsListResponseData(
    commands: _need(json, 'commands', (Object? v) => _asList<Command>(v, (Object? e) => Command.fromJson(_asMap(e)))),
    reason: _maybe(json, 'reason', _asString),
    complete: _maybe(json, 'complete', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'commands': <Object?>[for (final Command e in commands) e.toJson()],
    if (reason != null) 'reason': reason,
    if (complete != null) 'complete': complete,
  };

  final List<Command> commands;

  /// Why the list is empty or not ready yet (for example not_loaded or not_here).
  final String? reason;

  /// Whether this list names every command the tool accepts.
  final bool? complete;
}

/// The prompt was answered.
class PromptAnswerResponse {
  const PromptAnswerResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory PromptAnswerResponse.fromJson(JsonMap json) => PromptAnswerResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => PromptAnswerResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final PromptAnswerResponseData data;
}

/// The answer.
class PromptAnswerResponseData {
  const PromptAnswerResponseData({
    this.answered = true,
    this.relayed,
  });

  factory PromptAnswerResponseData.fromJson(JsonMap json) => PromptAnswerResponseData(
    answered: _need(json, 'answered', _asBool),
    relayed: _maybe(json, 'relayed', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'answered': answered,
    if (relayed != null) 'relayed': relayed,
  };

  final bool answered;

  /// Additive: true when a Can Be Master Mac that isn't the primary passed the command on to the primary. Absent otherwise.
  final bool? relayed;
}

/// The session is starting.
class SessionNewResponse {
  const SessionNewResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory SessionNewResponse.fromJson(JsonMap json) => SessionNewResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => SessionNewResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final SessionNewResponseData data;
}

/// The answer.
class SessionNewResponseData {
  const SessionNewResponseData({
    this.started = true,
    this.relayed,
  });

  factory SessionNewResponseData.fromJson(JsonMap json) => SessionNewResponseData(
    started: _need(json, 'started', _asBool),
    relayed: _maybe(json, 'relayed', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'started': started,
    if (relayed != null) 'relayed': relayed,
  };

  final bool started;

  /// Additive: true when a Can Be Master Mac that isn't the primary passed the command on to the primary. Absent otherwise.
  final bool? relayed;
}

/// The session to switch to.
class SessionTakeoverResponse {
  const SessionTakeoverResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory SessionTakeoverResponse.fromJson(JsonMap json) => SessionTakeoverResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => SessionTakeoverResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final SessionTakeoverResponseData data;
}

/// The answer.
class SessionTakeoverResponseData {
  const SessionTakeoverResponseData({
    required this.sessionId,
    this.resumed = true,
    this.stoppedPid,
  });

  factory SessionTakeoverResponseData.fromJson(JsonMap json) => SessionTakeoverResponseData(
    sessionId: _need(json, 'sessionId', _asString),
    resumed: _need(json, 'resumed', _asBool),
    stoppedPid: _maybe(json, 'stoppedPid', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'sessionId': sessionId,
    'resumed': resumed,
    if (stoppedPid != null) 'stoppedPid': stoppedPid,
  };

  /// The new session's id; a pty: id while it is still starting.
  final String sessionId;
  final bool resumed;

  /// The pid of the original claude process that was stopped.
  final int? stoppedPid;
}

/// Recent folders.
class ProjectsRecentResponse {
  const ProjectsRecentResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory ProjectsRecentResponse.fromJson(JsonMap json) => ProjectsRecentResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => ProjectsRecentResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final ProjectsRecentResponseData data;
}

/// The answer.
class ProjectsRecentResponseData {
  const ProjectsRecentResponseData({
    required this.projects,
  });

  factory ProjectsRecentResponseData.fromJson(JsonMap json) => ProjectsRecentResponseData(
    projects: _need(json, 'projects', (Object? v) => _asList<String>(v, _asString)),
  );

  JsonMap toJson() => <String, Object?>{
    'projects': projects,
  };

  final List<String> projects;
}

/// Subscribed.
class SubscribeResponse {
  const SubscribeResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory SubscribeResponse.fromJson(JsonMap json) => SubscribeResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => SubscribeResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final SubscribeResponseData data;
}

/// The answer.
class SubscribeResponseData {
  const SubscribeResponseData({
    this.subscribed = true,
  });

  factory SubscribeResponseData.fromJson(JsonMap json) => SubscribeResponseData(
    subscribed: _need(json, 'subscribed', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'subscribed': subscribed,
  };

  final bool subscribed;
}

/// Unsubscribed.
class UnsubscribeResponse {
  const UnsubscribeResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory UnsubscribeResponse.fromJson(JsonMap json) => UnsubscribeResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => UnsubscribeResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final UnsubscribeResponseData data;
}

/// The answer.
class UnsubscribeResponseData {
  const UnsubscribeResponseData({
    this.subscribed = false,
  });

  factory UnsubscribeResponseData.fromJson(JsonMap json) => UnsubscribeResponseData(
    subscribed: _need(json, 'subscribed', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'subscribed': subscribed,
  };

  final bool subscribed;
}

/// The inbox as the Mac keeps it.
class InboxListResponse {
  const InboxListResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory InboxListResponse.fromJson(JsonMap json) => InboxListResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => InboxListResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final InboxListResponseData data;
}

/// The answer.
class InboxListResponseData {
  const InboxListResponseData({
    required this.items,
    required this.unread,
  });

  factory InboxListResponseData.fromJson(JsonMap json) => InboxListResponseData(
    items: _need(json, 'items', (Object? v) => _asList<InboxItem>(v, (Object? e) => InboxItem.fromJson(_asMap(e)))),
    unread: _need(json, 'unread', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'items': <Object?>[for (final InboxItem e in items) e.toJson()],
    'unread': unread,
  };

  final List<InboxItem> items;

  /// Open items not seen yet.
  final int unread;
}

/// Whether this answer was the one taken.
class InboxAnswerResponse {
  const InboxAnswerResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory InboxAnswerResponse.fromJson(JsonMap json) => InboxAnswerResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => InboxAnswerResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final InboxAnswerResponseData data;
}

/// The answer.
class InboxAnswerResponseData {
  const InboxAnswerResponseData({
    required this.answered,
    required this.state,
    this.answer,
  });

  factory InboxAnswerResponseData.fromJson(JsonMap json) => InboxAnswerResponseData(
    answered: _need(json, 'answered', _asBool),
    state: _need(json, 'state', _asString),
    answer: _maybe(json, 'answer', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'answered': answered,
    'state': state,
    if (answer != null) 'answer': answer,
  };

  /// False when the item was already answered, expired or withdrawn.
  final bool answered;
  final String state;

  /// The action that answered the item, when one did.
  final String? answer;
}

/// The Mac refused a request, or could not read the frame (then there is no id).
class ErrorResponse {
  const ErrorResponse({
    this.id,
    this.ok = false,
    required this.error,
  });

  factory ErrorResponse.fromJson(JsonMap json) => ErrorResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    error: _need(json, 'error', (Object? v) => ErrorResponseError.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'error': error.toJson(),
  };

  final Object? id;
  final bool ok;

  /// What went wrong.
  final ErrorResponseError error;
}

/// What went wrong.
class ErrorResponseError {
  const ErrorResponseError({
    required this.code,
    required this.message,
    this.primary,
  });

  factory ErrorResponseError.fromJson(JsonMap json) => ErrorResponseError(
    code: _need(json, 'code', (Object? v) => ErrorCode.parse(_asString(v))),
    message: _need(json, 'message', _asString),
    primary: _maybe(json, 'primary', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'code': code.wire,
    'message': message,
    if (primary != null) 'primary': primary,
  };

  final ErrorCode code;

  /// Text for the person, in English. Never parse it.
  final String message;

  /// Additive: with primary_unreachable, the name of the primary this Mac couldn't reach.
  final String? primary;
}

/// The session list changed (also sent once on subscribe).
class SessionsEvent {
  const SessionsEvent({
    this.event = 'sessions',
    required this.data,
  });

  factory SessionsEvent.fromJson(JsonMap json) => SessionsEvent(
    event: _need(json, 'event', _asString),
    data: _need(json, 'data', (Object? v) => _asList<Session>(v, (Object? e) => Session.fromJson(_asMap(e)))),
  );

  JsonMap toJson() => <String, Object?>{
    'event': event,
    'data': <Object?>[for (final Session e in data) e.toJson()],
  };

  final String event;
  final List<Session> data;
}

/// A new question or permission.
class PromptEvent {
  const PromptEvent({
    this.event = 'prompt',
    required this.sessionId,
    required this.prompt,
  });

  factory PromptEvent.fromJson(JsonMap json) => PromptEvent(
    event: _need(json, 'event', _asString),
    sessionId: _need(json, 'sessionId', _asString),
    prompt: _need(json, 'prompt', (Object? v) => Prompt.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    'event': event,
    'sessionId': sessionId,
    'prompt': prompt.toJson(),
  };

  final String event;
  final String sessionId;
  final Prompt prompt;
}

/// A prompt was answered elsewhere or timed out.
class PromptResolvedEvent {
  const PromptResolvedEvent({
    this.event = 'prompt',
    required this.requestId,
    this.resolved = true,
  });

  factory PromptResolvedEvent.fromJson(JsonMap json) => PromptResolvedEvent(
    event: _need(json, 'event', _asString),
    requestId: _need(json, 'requestId', _asString),
    resolved: _need(json, 'resolved', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'event': event,
    'requestId': requestId,
    'resolved': resolved,
  };

  final String event;
  final String requestId;
  final bool resolved;
}

/// New messages in the subscribed session.
class ChatEvent {
  const ChatEvent({
    this.event = 'chat',
    required this.sessionId,
    required this.messages,
  });

  factory ChatEvent.fromJson(JsonMap json) => ChatEvent(
    event: _need(json, 'event', _asString),
    sessionId: _need(json, 'sessionId', _asString),
    messages: _need(json, 'messages', (Object? v) => _asList<ChatMessage>(v, (Object? e) => ChatMessage.fromJson(_asMap(e)))),
  );

  JsonMap toJson() => <String, Object?>{
    'event': event,
    'sessionId': sessionId,
    'messages': <Object?>[for (final ChatMessage e in messages) e.toJson()],
  };

  final String event;
  final String sessionId;
  final List<ChatMessage> messages;
}

/// The person chose Open on the Mac: the phone should come to the front.
class OpenEvent {
  const OpenEvent({
    this.event = 'open',
  });

  factory OpenEvent.fromJson(JsonMap json) => OpenEvent(
    event: _need(json, 'event', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'event': event,
  };

  final String event;
}

/// An inbox item was raised or changed. Sent only to a connection that subscribed with inbox: true.
class InboxEvent {
  const InboxEvent({
    this.event = 'inbox',
    required this.item,
  });

  factory InboxEvent.fromJson(JsonMap json) => InboxEvent(
    event: _need(json, 'event', _asString),
    item: _need(json, 'item', (Object? v) => InboxItem.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    'event': event,
    'item': item.toJson(),
  };

  final String event;
  final InboxItem item;
}

/// An inbox item was removed from the Mac's inbox.
class InboxRemovedEvent {
  const InboxRemovedEvent({
    this.event = 'inbox',
    required this.removed,
  });

  factory InboxRemovedEvent.fromJson(JsonMap json) => InboxRemovedEvent(
    event: _need(json, 'event', _asString),
    removed: _need(json, 'removed', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'event': event,
    'removed': removed,
  };

  final String event;

  /// The removed item's id.
  final String removed;
}

/// Additive: a Can Be Master machine of the Mac's cluster, for a phone that wants a way in when the primary is down.
class ClusterNode {
  const ClusterNode({
    required this.id,
    required this.name,
    required this.addrs,
    required this.fingerprint,
    required this.canBeMaster,
    required this.online,
  });

  factory ClusterNode.fromJson(JsonMap json) => ClusterNode(
    id: _need(json, 'id', _asString),
    name: _need(json, 'name', _asString),
    addrs: _need(json, 'addrs', (Object? v) => _asList<String>(v, _asString)),
    fingerprint: _need(json, 'fingerprint', _asString),
    canBeMaster: _need(json, 'canBeMaster', _asBool),
    online: _need(json, 'online', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    'name': name,
    'addrs': addrs,
    'fingerprint': fingerprint,
    'canBeMaster': canBeMaster,
    'online': online,
  };

  /// The node's id.
  final String id;

  /// The name to show.
  final String name;

  /// Addresses the machine's bridge may be reached at, host:port.
  final List<String> addrs;

  /// The SHA-256 fingerprint, lower-case hex, of the certificate this machine's bridge serves.
  final String fingerprint;
  final bool canBeMaster;

  /// False while the Mac answering can't reach it.
  final bool online;
}

/// Additive: the cluster this Mac belongs to. Absent from a Mac in no cluster and from an older Mac; the phone then knows one machine.
class HelloCluster {
  const HelloCluster({
    required this.primary,
    required this.term,
    required this.nodes,
  });

  factory HelloCluster.fromJson(JsonMap json) => HelloCluster(
    primary: _need(json, 'primary', _asString),
    term: _need(json, 'term', _asInt),
    nodes: _need(json, 'nodes', (Object? v) => _asList<ClusterNode>(v, (Object? e) => ClusterNode.fromJson(_asMap(e)))),
  );

  JsonMap toJson() => <String, Object?>{
    'primary': primary,
    'term': term,
    'nodes': <Object?>[for (final ClusterNode e in nodes) e.toJson()],
  };

  /// The primary's node id.
  final String primary;

  /// The primary's term; a higher one is newer.
  final int term;

  /// Every Can Be Master machine.
  final List<ClusterNode> nodes;
}

/// A command this Mac holds until the primary can be reached.
class HeldRef {
  const HeldRef({
    required this.id,
    required this.at,
  });

  factory HeldRef.fromJson(JsonMap json) => HeldRef(
    id: _need(json, 'id', _asString),
    at: _need(json, 'at', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    'at': at,
  };

  /// The held command's id, for held.cancel and held.confirm.
  final String id;

  /// When it was held, in milliseconds since 1970.
  final int at;
}

/// A command held on this Mac, in the order it will be sent.
class HeldEntry {
  const HeldEntry({
    required this.id,
    required this.op,
    this.sessionId,
    required this.summary,
    required this.at,
    required this.waiting,
    this.key,
  });

  factory HeldEntry.fromJson(JsonMap json) => HeldEntry(
    id: _need(json, 'id', _asString),
    op: _need(json, 'op', _asString),
    sessionId: _maybe(json, 'sessionId', _asString),
    summary: _need(json, 'summary', _asString),
    at: _need(json, 'at', _asInt),
    waiting: _need(json, 'waiting', _asBool),
    key: _maybe(json, 'key', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    'op': op,
    if (sessionId != null) 'sessionId': sessionId,
    'summary': summary,
    'at': at,
    'waiting': waiting,
    if (key != null) 'key': key,
  };

  final String id;

  /// The phone op that was held, such as session.message.
  final String op;

  /// The session it is for, when it is for one.
  final String? sessionId;

  /// A short line to show, such as the start of the message.
  final String summary;

  /// When it was held, in milliseconds since 1970.
  final int at;

  /// True when it was held for over an hour: it is sent only after held.confirm.
  final bool waiting;

  /// Additive: the key the phone sent with the command, when it sent one. held.cancel takes it in place of heldId.
  final String? key;
}

/// A held command that was dropped instead of sent, with the reason to show.
class HeldNotice {
  const HeldNotice({
    required this.id,
    required this.reason,
    required this.at,
  });

  factory HeldNotice.fromJson(JsonMap json) => HeldNotice(
    id: _need(json, 'id', _asString),
    reason: _need(json, 'reason', _asString),
    at: _need(json, 'at', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    'reason': reason,
    'at': at,
  };

  /// The dropped entry's id.
  final String id;

  /// Text for the person, in English.
  final String reason;

  /// When it was dropped, in milliseconds since 1970.
  final int at;
}

/// The commands this Mac holds. Paired phone only.
class HeldListRequest {
  const HeldListRequest({
    this.id,
    this.op = 'held.list',
  });

  factory HeldListRequest.fromJson(JsonMap json) => HeldListRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
  };

  final Object? id;
  final String op;
}

/// Drops a held command, by heldId or by key. Paired phone only.
class HeldCancelRequest {
  const HeldCancelRequest({
    this.id,
    this.op = 'held.cancel',
    this.heldId,
    this.key,
  });

  factory HeldCancelRequest.fromJson(JsonMap json) => HeldCancelRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    heldId: _maybe(json, 'heldId', _asString),
    key: _maybe(json, 'key', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    if (heldId != null) 'heldId': heldId,
    if (key != null) 'key': key,
  };

  final Object? id;
  final String op;

  /// The held command's id. Either this or key.
  final String? heldId;

  /// Additive: the key the phone sent with the command, as an alternative to heldId. Looked up among this phone's own held and sent commands.
  final String? key;
}

/// Sends a held command that waited over an hour, after the fresh ones. Paired phone only.
class HeldConfirmRequest {
  const HeldConfirmRequest({
    this.id,
    this.op = 'held.confirm',
    required this.heldId,
  });

  factory HeldConfirmRequest.fromJson(JsonMap json) => HeldConfirmRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    heldId: _need(json, 'heldId', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'heldId': heldId,
  };

  final Object? id;
  final String op;

  /// The held command's id.
  final String heldId;
}

/// The command is held on this Mac until the primary can be reached; it is not sent yet.
class HeldResponse {
  const HeldResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory HeldResponse.fromJson(JsonMap json) => HeldResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => HeldResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final HeldResponseData data;
}

/// The answer.
class HeldResponseData {
  const HeldResponseData({
    required this.held,
  });

  factory HeldResponseData.fromJson(JsonMap json) => HeldResponseData(
    held: _need(json, 'held', (Object? v) => HeldRef.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    'held': held.toJson(),
  };

  final HeldRef held;
}

/// What this Mac holds.
class HeldListResponse {
  const HeldListResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory HeldListResponse.fromJson(JsonMap json) => HeldListResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => HeldListResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final HeldListResponseData data;
}

/// The answer.
class HeldListResponseData {
  const HeldListResponseData({
    required this.entries,
    this.notices,
  });

  factory HeldListResponseData.fromJson(JsonMap json) => HeldListResponseData(
    entries: _need(json, 'entries', (Object? v) => _asList<HeldEntry>(v, (Object? e) => HeldEntry.fromJson(_asMap(e)))),
    notices: _maybe(json, 'notices', (Object? v) => _asList<HeldNotice>(v, (Object? e) => HeldNotice.fromJson(_asMap(e)))),
  );

  JsonMap toJson() => <String, Object?>{
    'entries': <Object?>[for (final HeldEntry e in entries) e.toJson()],
    if (notices != null) 'notices': <Object?>[for (final HeldNotice e in notices!) e.toJson()],
  };

  final List<HeldEntry> entries;

  /// The last commands dropped, newest last.
  final List<HeldNotice>? notices;
}

/// The held command is gone.
class HeldCancelResponse {
  const HeldCancelResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory HeldCancelResponse.fromJson(JsonMap json) => HeldCancelResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => HeldCancelResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final HeldCancelResponseData data;
}

/// The answer.
class HeldCancelResponseData {
  const HeldCancelResponseData({
    required this.cancelled,
    this.delivered,
    this.inFlight,
  });

  factory HeldCancelResponseData.fromJson(JsonMap json) => HeldCancelResponseData(
    cancelled: _need(json, 'cancelled', _asBool),
    delivered: _maybe(json, 'delivered', _asBool),
    inFlight: _maybe(json, 'inFlight', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'cancelled': cancelled,
    if (delivered != null) 'delivered': delivered,
    if (inFlight != null) 'inFlight': inFlight,
  };

  final bool cancelled;

  /// True when the command was already sent, so there was nothing to cancel.
  final bool? delivered;

  /// True when the Mac is sending the command right now and the result isn't known yet, so it can't be cancelled.
  final bool? inFlight;
}

/// The waiting command will be sent in order.
class HeldConfirmResponse {
  const HeldConfirmResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory HeldConfirmResponse.fromJson(JsonMap json) => HeldConfirmResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => HeldConfirmResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final HeldConfirmResponseData data;
}

/// The answer.
class HeldConfirmResponseData {
  const HeldConfirmResponseData({
    required this.confirmed,
  });

  factory HeldConfirmResponseData.fromJson(JsonMap json) => HeldConfirmResponseData(
    confirmed: _need(json, 'confirmed', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'confirmed': confirmed,
  };

  /// False when no waiting command has that id.
  final bool confirmed;
}

/// What this Mac holds changed. Sent only to a connection that subscribed with held: true.
class HeldChangedEvent {
  const HeldChangedEvent({
    this.event = 'held.changed',
    required this.entries,
    this.notices,
  });

  factory HeldChangedEvent.fromJson(JsonMap json) => HeldChangedEvent(
    event: _need(json, 'event', _asString),
    entries: _need(json, 'entries', (Object? v) => _asList<HeldEntry>(v, (Object? e) => HeldEntry.fromJson(_asMap(e)))),
    notices: _maybe(json, 'notices', (Object? v) => _asList<HeldNotice>(v, (Object? e) => HeldNotice.fromJson(_asMap(e)))),
  );

  JsonMap toJson() => <String, Object?>{
    'event': event,
    'entries': <Object?>[for (final HeldEntry e in entries) e.toJson()],
    if (notices != null) 'notices': <Object?>[for (final HeldNotice e in notices!) e.toJson()],
  };

  final String event;
  final List<HeldEntry> entries;
  final List<HeldNotice>? notices;
}

/// A machine of the cluster, for the phone's Machines popup. Online or not, Can Be Master or not.
class ClusterMachine {
  const ClusterMachine({
    required this.id,
    required this.name,
    required this.online,
    required this.canBeMaster,
    required this.ready,
    this.setAt,
    required this.canResume,
  });

  factory ClusterMachine.fromJson(JsonMap json) => ClusterMachine(
    id: _need(json, 'id', _asString),
    name: _need(json, 'name', _asString),
    online: _need(json, 'online', _asBool),
    canBeMaster: _need(json, 'canBeMaster', _asBool),
    ready: _need(json, 'ready', _asBool),
    setAt: _maybe(json, 'setAt', _asInt),
    canResume: _need(json, 'canResume', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    'name': name,
    'online': online,
    'canBeMaster': canBeMaster,
    'ready': ready,
    if (setAt != null) 'setAt': setAt,
    'canResume': canResume,
  };

  /// The node's id.
  final String id;

  /// The name to show.
  final String name;
  final bool online;

  /// False: the machine only controls jobs, it is listed but can't be picked.
  final bool canBeMaster;

  /// True when the machine's own readiness checks pass.
  final bool ready;

  /// Wall time in milliseconds since 1970 of the newest snapshot set the machine holds; absent when it holds none.
  final int? setAt;

  /// canBeMaster, ready and a set: sessions continue there from setAt.
  final bool canResume;
}

/// Additive: the machines a phone can pick when no primary is reachable. An older Mac answers invalid, and the phone hides the popup. Paired phone only.
class ClusterMachinesRequest {
  const ClusterMachinesRequest({
    this.id,
    this.op = 'cluster.machines',
  });

  factory ClusterMachinesRequest.fromJson(JsonMap json) => ClusterMachinesRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
  };

  final Object? id;
  final String op;
}

/// Additive: move the primary to a machine now, when the old primary can't be reached. Handled on the Mac the phone reached and never held or relayed. Needs the Mac to be allowed to act.
class ClusterPromoteRequest {
  const ClusterPromoteRequest({
    this.id,
    this.op = 'cluster.promote',
    required this.node,
    this.confirmed,
  });

  factory ClusterPromoteRequest.fromJson(JsonMap json) => ClusterPromoteRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    node: _need(json, 'node', _asString),
    confirmed: _maybe(json, 'confirmed', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'node': node,
    if (confirmed != null) 'confirmed': confirmed,
  };

  final Object? id;
  final String op;

  /// The machine's id, from cluster.machines.
  final String node;

  /// True after the person saw the text of an earlier needsConfirm answer and chose Move Anyway.
  final bool? confirmed;
}

/// The machines of the cluster this Mac knows.
class ClusterMachinesResponse {
  const ClusterMachinesResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory ClusterMachinesResponse.fromJson(JsonMap json) => ClusterMachinesResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => ClusterMachinesResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final ClusterMachinesResponseData data;
}

/// The answer.
class ClusterMachinesResponseData {
  const ClusterMachinesResponseData({
    required this.machines,
  });

  factory ClusterMachinesResponseData.fromJson(JsonMap json) => ClusterMachinesResponseData(
    machines: _need(json, 'machines', (Object? v) => _asList<ClusterMachine>(v, (Object? e) => ClusterMachine.fromJson(_asMap(e)))),
  );

  JsonMap toJson() => <String, Object?>{
    'machines': <Object?>[for (final ClusterMachine e in machines) e.toJson()],
  };

  final List<ClusterMachine> machines;
}

/// What the promote did. One of step, relayed or needsConfirm.
class ClusterPromoteResponse {
  const ClusterPromoteResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory ClusterPromoteResponse.fromJson(JsonMap json) => ClusterPromoteResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => ClusterPromoteResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final ClusterPromoteResponseData data;
}

/// The answer.
class ClusterPromoteResponseData {
  const ClusterPromoteResponseData({
    this.step,
    this.relayed,
    this.text,
    this.needsConfirm,
  });

  factory ClusterPromoteResponseData.fromJson(JsonMap json) => ClusterPromoteResponseData(
    step: _maybe(json, 'step', _asString),
    relayed: _maybe(json, 'relayed', _asBool),
    text: _maybe(json, 'text', _asString),
    needsConfirm: _maybe(json, 'needsConfirm', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (step != null) 'step': step,
    if (relayed != null) 'relayed': relayed,
    if (text != null) 'text': text,
    if (needsConfirm != null) 'needsConfirm': needsConfirm,
  };

  /// Where the promote is; it goes on after this answer.
  final String? step;

  /// True when the old primary was reachable through another machine: nothing moved.
  final bool? relayed;

  /// With relayed: the words to show, such as m5 is reachable through m1; nothing moved.
  final String? text;

  /// The risk the person must accept first; ask again with confirmed true to go on.
  final String? needsConfirm;
}

/// A work item of the maintainer bots, as the board draws it. Every field but id may be missing; a title the Mac built from typed fields stands in for a proposal's own words.
class WorkItem {
  const WorkItem({
    required this.id,
    this.project,
    this.parent,
    this.kind,
    this.title,
    this.state,
    this.shown,
    this.detail,
    this.owner,
    this.priority,
    this.origin,
    this.seen,
    this.rev,
    this.held,
    this.untilMs,
    this.links,
    this.children,
    this.createdMs,
    this.updatedMs,
    this.since,
    this.tasks,
    this.step,
    this.progress,
    this.pr,
    this.checks,
    this.proofReady,
  });

  factory WorkItem.fromJson(JsonMap json) => WorkItem(
    id: _need(json, 'id', _asString),
    project: _maybe(json, 'project', _asString),
    parent: _maybe(json, 'parent', _asString),
    kind: _maybe(json, 'kind', _asString),
    title: _maybe(json, 'title', _asString),
    state: _maybe(json, 'state', _asString),
    shown: _maybe(json, 'shown', _asString),
    detail: _maybe(json, 'detail', _asString),
    owner: _maybe(json, 'owner', _asString),
    priority: _maybe(json, 'priority', _asString),
    origin: _maybe(json, 'origin', _asString),
    seen: _maybe(json, 'seen', _asBool),
    rev: _maybe(json, 'rev', _asInt),
    held: _maybe(json, 'held', _asBool),
    untilMs: _maybe(json, 'untilMs', _asInt),
    links: _maybe(json, 'links', (Object? v) => WorkItemLinks.fromJson(_asMap(v))),
    children: _maybe(json, 'children', (Object? v) => _asList<WorkItemChildrenItem>(v, (Object? e) => WorkItemChildrenItem.fromJson(_asMap(e)))),
    createdMs: _maybe(json, 'createdMs', _asInt),
    updatedMs: _maybe(json, 'updatedMs', _asInt),
    since: _maybe(json, 'since', _asInt),
    tasks: _maybe(json, 'tasks', (Object? v) => WorkItemTasks.fromJson(_asMap(v))),
    step: _maybe(json, 'step', _asString),
    progress: _maybe(json, 'progress', (Object? v) => WorkProgress.fromJson(_asMap(v))),
    pr: _maybe(json, 'pr', (Object? v) => WorkPr.fromJson(_asMap(v))),
    checks: _maybe(json, 'checks', (Object? v) => WorkCheckCounts.fromJson(_asMap(v))),
    proofReady: _maybe(json, 'proofReady', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    if (project != null) 'project': project,
    if (parent != null) 'parent': parent,
    if (kind != null) 'kind': kind,
    if (title != null) 'title': title,
    if (state != null) 'state': state,
    if (shown != null) 'shown': shown,
    if (detail != null) 'detail': detail,
    if (owner != null) 'owner': owner,
    if (priority != null) 'priority': priority,
    if (origin != null) 'origin': origin,
    if (seen != null) 'seen': seen,
    if (rev != null) 'rev': rev,
    if (held != null) 'held': held,
    if (untilMs != null) 'untilMs': untilMs,
    if (links != null) 'links': links!.toJson(),
    if (children != null) 'children': <Object?>[for (final WorkItemChildrenItem e in children!) e.toJson()],
    if (createdMs != null) 'createdMs': createdMs,
    if (updatedMs != null) 'updatedMs': updatedMs,
    if (since != null) 'since': since,
    if (tasks != null) 'tasks': tasks!.toJson(),
    if (step != null) 'step': step,
    if (progress != null) 'progress': progress!.toJson(),
    if (pr != null) 'pr': pr!.toJson(),
    if (checks != null) 'checks': checks!.toJson(),
    if (proofReady != null) 'proofReady': proofReady,
  };

  final String id;
  final String? project;

  /// The parent item's id.
  final String? parent;

  /// bug, feature, docs or chore.
  final String? kind;
  final String? title;
  final String? state;

  /// The board group: waiting_for_you, blocked, review, building, planning, queued, parked, proposed, done or closed.
  final String? shown;
  final String? detail;

  /// The bot that holds the item.
  final String? owner;
  final String? priority;

  /// agent, issue or app.
  final String? origin;
  final bool? seen;
  final int? rev;

  /// True after a stop; the Mac's app resumes it.
  final bool? held;

  /// When a parked item returns.
  final int? untilMs;

  /// The issue and the pull request, as references.
  final WorkItemLinks? links;
  final List<WorkItemChildrenItem>? children;
  final int? createdMs;
  final int? updatedMs;

  /// When the item entered its state, in ms.
  final int? since;

  /// Tasks done and in all.
  final WorkItemTasks? tasks;

  /// The task being done.
  final String? step;

  /// Only a build item has it, and only work.get sends it.
  final WorkProgress? progress;

  /// The item's draft pull request. work.get only.
  final WorkPr? pr;

  /// The item's checks. work.get only.
  final WorkCheckCounts? checks;

  /// True when work.proof has a proof for the item. work.get only.
  final bool? proofReady;
}

/// The issue and the pull request, as references.
class WorkItemLinks {
  const WorkItemLinks({
    this.issue,
    this.pr,
  });

  factory WorkItemLinks.fromJson(JsonMap json) => WorkItemLinks(
    issue: _maybe(json, 'issue', _asString),
    pr: _maybe(json, 'pr', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (issue != null) 'issue': issue,
    if (pr != null) 'pr': pr,
  };

  final String? issue;
  final String? pr;
}

/// A child item.
class WorkItemChildrenItem {
  const WorkItemChildrenItem({
    required this.id,
    this.shown,
  });

  factory WorkItemChildrenItem.fromJson(JsonMap json) => WorkItemChildrenItem(
    id: _need(json, 'id', _asString),
    shown: _maybe(json, 'shown', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    if (shown != null) 'shown': shown,
  };

  final String id;
  final String? shown;
}

/// Tasks done and in all.
class WorkItemTasks {
  const WorkItemTasks({
    this.done,
    this.total,
  });

  factory WorkItemTasks.fromJson(JsonMap json) => WorkItemTasks(
    done: _maybe(json, 'done', _asInt),
    total: _maybe(json, 'total', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    if (done != null) 'done': done,
    if (total != null) 'total': total,
  };

  final int? done;
  final int? total;
}

/// One task of an item.
class WorkTask {
  const WorkTask({
    required this.n,
    this.title,
    this.status,
  });

  factory WorkTask.fromJson(JsonMap json) => WorkTask(
    n: _need(json, 'n', _asInt),
    title: _maybe(json, 'title', _asString),
    status: _maybe(json, 'status', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'n': n,
    if (title != null) 'title': title,
    if (status != null) 'status': status,
  };

  final int n;
  final String? title;

  /// todo, doing, done or skipped.
  final String? status;
}

/// One line of an item's log.
class WorkLogLine {
  const WorkLogLine({
    required this.n,
    this.atMs,
    this.kind,
    this.by,
    this.card,
    this.device,
    this.from,
    this.to,
    this.run,
    this.count,
  });

  factory WorkLogLine.fromJson(JsonMap json) => WorkLogLine(
    n: _need(json, 'n', _asInt),
    atMs: _maybe(json, 'atMs', _asInt),
    kind: _maybe(json, 'kind', _asString),
    by: _maybe(json, 'by', _asString),
    card: _maybe(json, 'card', _asString),
    device: _maybe(json, 'device', _asString),
    from: _maybe(json, 'from', _asString),
    to: _maybe(json, 'to', _asString),
    run: _maybe(json, 'run', _asString),
    count: _maybe(json, 'count', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'n': n,
    if (atMs != null) 'atMs': atMs,
    if (kind != null) 'kind': kind,
    if (by != null) 'by': by,
    if (card != null) 'card': card,
    if (device != null) 'device': device,
    if (from != null) 'from': from,
    if (to != null) 'to': to,
    if (run != null) 'run': run,
    if (count != null) 'count': count,
  };

  final int n;
  final int? atMs;
  final String? kind;
  final String? by;

  /// The consent card behind it.
  final String? card;
  final String? device;
  final String? from;
  final String? to;
  final String? run;
  final int? count;
}

/// A note on an item. A steering note's text never reaches a phone.
class WorkNote {
  const WorkNote({
    required this.n,
    this.kind,
    this.by,
    this.atMs,
    this.forBot,
    this.usedBy,
    this.text,
  });

  factory WorkNote.fromJson(JsonMap json) => WorkNote(
    n: _need(json, 'n', _asInt),
    kind: _maybe(json, 'kind', _asString),
    by: _maybe(json, 'by', _asString),
    atMs: _maybe(json, 'atMs', _asInt),
    forBot: _maybe(json, 'forBot', _asString),
    usedBy: _maybe(json, 'usedBy', _asString),
    text: _maybe(json, 'text', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'n': n,
    if (kind != null) 'kind': kind,
    if (by != null) 'by': by,
    if (atMs != null) 'atMs': atMs,
    if (forBot != null) 'forBot': forBot,
    if (usedBy != null) 'usedBy': usedBy,
    if (text != null) 'text': text,
  };

  final int n;
  final String? kind;
  final String? by;
  final int? atMs;

  /// The bot it is for.
  final String? forBot;

  /// The run that used it.
  final String? usedBy;
  final String? text;
}

/// An output a bot kept. Its text is read with output.get.
class WorkOutput {
  const WorkOutput({
    required this.id,
    this.kind,
    this.mime,
    this.size,
    this.run,
    this.item,
    this.bot,
    this.project,
    this.trust,
    this.pinned,
    this.createdMs,
  });

  factory WorkOutput.fromJson(JsonMap json) => WorkOutput(
    id: _need(json, 'id', _asString),
    kind: _maybe(json, 'kind', _asString),
    mime: _maybe(json, 'mime', _asString),
    size: _maybe(json, 'size', _asInt),
    run: _maybe(json, 'run', _asString),
    item: _maybe(json, 'item', _asString),
    bot: _maybe(json, 'bot', _asString),
    project: _maybe(json, 'project', _asString),
    trust: _maybe(json, 'trust', _asString),
    pinned: _maybe(json, 'pinned', _asBool),
    createdMs: _maybe(json, 'createdMs', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    if (kind != null) 'kind': kind,
    if (mime != null) 'mime': mime,
    if (size != null) 'size': size,
    if (run != null) 'run': run,
    if (item != null) 'item': item,
    if (bot != null) 'bot': bot,
    if (project != null) 'project': project,
    if (trust != null) 'trust': trust,
    if (pinned != null) 'pinned': pinned,
    if (createdMs != null) 'createdMs': createdMs,
  };

  final String id;
  final String? kind;
  final String? mime;
  final int? size;
  final String? run;
  final String? item;
  final String? bot;
  final String? project;
  final String? trust;
  final bool? pinned;
  final int? createdMs;
}

/// The state of the bots on the Mac.
class WorkBots {
  const WorkBots({
    required this.enabled,
    this.waiting,
    this.waitingMax,
    this.parkedUntil,
    this.weekShare,
  });

  factory WorkBots.fromJson(JsonMap json) => WorkBots(
    enabled: _need(json, 'enabled', _asBool),
    waiting: _maybe(json, 'waiting', _asInt),
    waitingMax: _maybe(json, 'waitingMax', _asInt),
    parkedUntil: _maybe(json, 'parkedUntil', _asInt),
    weekShare: _maybe(json, 'weekShare', _asDouble),
  );

  JsonMap toJson() => <String, Object?>{
    'enabled': enabled,
    if (waiting != null) 'waiting': waiting,
    if (waitingMax != null) 'waitingMax': waitingMax,
    if (parkedUntil != null) 'parkedUntil': parkedUntil,
    if (weekShare != null) 'weekShare': weekShare,
  };

  /// The Bots switch.
  final bool enabled;

  /// Items waiting for the user.
  final int? waiting;
  final int? waitingMax;
  final int? parkedUntil;
  final double? weekShare;
}

/// The board: the work items of the Mac, newest first.
class WorkListRequest {
  const WorkListRequest({
    this.id,
    this.op = 'work.list',
    this.project,
    this.states,
    this.limit,
    this.before,
  });

  factory WorkListRequest.fromJson(JsonMap json) => WorkListRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    project: _maybe(json, 'project', _asString),
    states: _maybe(json, 'states', (Object? v) => _asList<String>(v, _asString)),
    limit: _maybe(json, 'limit', _asInt),
    before: _maybe(json, 'before', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    if (project != null) 'project': project,
    if (states != null) 'states': states,
    if (limit != null) 'limit': limit,
    if (before != null) 'before': before,
  };

  final Object? id;
  final String op;
  final String? project;
  final List<String>? states;

  /// At most 200.
  final int? limit;

  /// The next value of the last page.
  final String? before;
}

/// One item with its tasks, notes and log.
class WorkGetRequest {
  const WorkGetRequest({
    this.id,
    this.op = 'work.get',
    required this.itemId,
    this.after,
    this.limit,
  });

  factory WorkGetRequest.fromJson(JsonMap json) => WorkGetRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    itemId: _need(json, 'itemId', _asString),
    after: _maybe(json, 'after', _asInt),
    limit: _maybe(json, 'limit', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'itemId': itemId,
    if (after != null) 'after': after,
    if (limit != null) 'limit': limit,
  };

  final Object? id;
  final String op;

  /// The item's id.
  final String itemId;

  /// Only log lines after this number.
  final int? after;

  /// Log lines, at most 200.
  final int? limit;
}

/// Leaves a note for an item's next step. Needs the Mac to be allowed to act. A repeated key acts once.
class WorkSteerRequest {
  const WorkSteerRequest({
    this.id,
    this.op = 'work.steer',
    required this.itemId,
    required this.text,
    this.forBot,
    this.key,
  });

  factory WorkSteerRequest.fromJson(JsonMap json) => WorkSteerRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    itemId: _need(json, 'itemId', _asString),
    text: _need(json, 'text', _asString),
    forBot: _maybe(json, 'forBot', _asString),
    key: _maybe(json, 'key', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'itemId': itemId,
    'text': text,
    if (forBot != null) 'forBot': forBot,
    if (key != null) 'key': key,
  };

  final Object? id;
  final String op;
  final String itemId;

  /// At most 2000 characters.
  final String text;

  /// next, or a bot.
  final String? forBot;

  /// Names the request; a repeat answers the first reply.
  final String? key;
}

/// Approves, rejects, parks or retries an item. Needs the Mac to be allowed to act.
class WorkDecideRequest {
  const WorkDecideRequest({
    this.id,
    this.op = 'work.decide',
    required this.itemId,
    required this.action,
    this.key,
  });

  factory WorkDecideRequest.fromJson(JsonMap json) => WorkDecideRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    itemId: _need(json, 'itemId', _asString),
    action: _need(json, 'action', _asString),
    key: _maybe(json, 'key', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'itemId': itemId,
    'action': action,
    if (key != null) 'key': key,
  };

  final Object? id;
  final String op;
  final String itemId;

  /// approve, reject, park or retry.
  final String action;
  final String? key;
}

/// Ends the running step of an item, a project's items or all. The state stays; the item is held until the Mac's app resumes it.
class WorkStopRequest {
  const WorkStopRequest({
    this.id,
    this.op = 'work.stop',
    this.itemId,
    this.project,
    this.all,
    this.key,
  });

  factory WorkStopRequest.fromJson(JsonMap json) => WorkStopRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    itemId: _maybe(json, 'itemId', _asString),
    project: _maybe(json, 'project', _asString),
    all: _maybe(json, 'all', _asBool),
    key: _maybe(json, 'key', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    if (itemId != null) 'itemId': itemId,
    if (project != null) 'project': project,
    if (all != null) 'all': all,
    if (key != null) 'key': key,
  };

  final Object? id;
  final String op;
  final String? itemId;
  final String? project;
  final bool? all;
  final String? key;
}

/// The outputs bots kept, for an item, a bot or a project.
class WorkOutputsRequest {
  const WorkOutputsRequest({
    this.id,
    this.op = 'work.outputs',
    this.itemId,
    this.bot,
    this.project,
    this.before,
  });

  factory WorkOutputsRequest.fromJson(JsonMap json) => WorkOutputsRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    itemId: _maybe(json, 'itemId', _asString),
    bot: _maybe(json, 'bot', _asString),
    project: _maybe(json, 'project', _asString),
    before: _maybe(json, 'before', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    if (itemId != null) 'itemId': itemId,
    if (bot != null) 'bot': bot,
    if (project != null) 'project': project,
    if (before != null) 'before': before,
  };

  final Object? id;
  final String op;
  final String? itemId;
  final String? bot;
  final String? project;
  final String? before;
}

/// The text of one output, cut to 64 KB. An output from outside data is refused.
class OutputGetRequest {
  const OutputGetRequest({
    this.id,
    this.op = 'output.get',
    required this.outputId,
  });

  factory OutputGetRequest.fromJson(JsonMap json) => OutputGetRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    outputId: _need(json, 'outputId', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'outputId': outputId,
  };

  final Object? id;
  final String op;
  final String outputId;
}

/// The board's items.
class WorkListResponse {
  const WorkListResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory WorkListResponse.fromJson(JsonMap json) => WorkListResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => WorkListResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final WorkListResponseData data;
}

/// The answer.
class WorkListResponseData {
  const WorkListResponseData({
    required this.items,
    this.next,
    this.bots,
    this.stale,
  });

  factory WorkListResponseData.fromJson(JsonMap json) => WorkListResponseData(
    items: _need(json, 'items', (Object? v) => _asList<WorkItem>(v, (Object? e) => WorkItem.fromJson(_asMap(e)))),
    next: _maybe(json, 'next', _asString),
    bots: _maybe(json, 'bots', (Object? v) => WorkBots.fromJson(_asMap(v))),
    stale: _maybe(json, 'stale', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'items': <Object?>[for (final WorkItem e in items) e.toJson()],
    if (next != null) 'next': next,
    if (bots != null) 'bots': bots!.toJson(),
    if (stale != null) 'stale': stale,
  };

  final List<WorkItem> items;

  /// Pass as before for the next page.
  final String? next;
  final WorkBots? bots;
  final bool? stale;
}

/// One item.
class WorkGetResponse {
  const WorkGetResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory WorkGetResponse.fromJson(JsonMap json) => WorkGetResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => WorkGetResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final WorkGetResponseData data;
}

/// The answer.
class WorkGetResponseData {
  const WorkGetResponseData({
    required this.item,
    required this.tasks,
    required this.events,
    required this.notes,
    required this.hasMore,
  });

  factory WorkGetResponseData.fromJson(JsonMap json) => WorkGetResponseData(
    item: _need(json, 'item', (Object? v) => WorkItem.fromJson(_asMap(v))),
    tasks: _need(json, 'tasks', (Object? v) => _asList<WorkTask>(v, (Object? e) => WorkTask.fromJson(_asMap(e)))),
    events: _need(json, 'events', (Object? v) => _asList<WorkLogLine>(v, (Object? e) => WorkLogLine.fromJson(_asMap(e)))),
    notes: _need(json, 'notes', (Object? v) => _asList<WorkNote>(v, (Object? e) => WorkNote.fromJson(_asMap(e)))),
    hasMore: _need(json, 'hasMore', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'item': item.toJson(),
    'tasks': <Object?>[for (final WorkTask e in tasks) e.toJson()],
    'events': <Object?>[for (final WorkLogLine e in events) e.toJson()],
    'notes': <Object?>[for (final WorkNote e in notes) e.toJson()],
    'hasMore': hasMore,
  };

  final WorkItem item;
  final List<WorkTask> tasks;
  final List<WorkLogLine> events;
  final List<WorkNote> notes;
  final bool hasMore;
}

/// Whether the note was taken.
class WorkSteerResponse {
  const WorkSteerResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory WorkSteerResponse.fromJson(JsonMap json) => WorkSteerResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => WorkSteerResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final WorkSteerResponseData data;
}

/// The answer.
class WorkSteerResponseData {
  const WorkSteerResponseData({
    this.noted,
    this.n,
    this.held,
  });

  factory WorkSteerResponseData.fromJson(JsonMap json) => WorkSteerResponseData(
    noted: _maybe(json, 'noted', _asBool),
    n: _maybe(json, 'n', _asInt),
    held: _maybe(json, 'held', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    if (noted != null) 'noted': noted,
    if (n != null) 'n': n,
    if (held != null) 'held': held,
  };

  final bool? noted;

  /// The note's number.
  final int? n;

  /// True when the note waits for the user on the Mac.
  final bool? held;
}

/// The item's state after the decision.
class WorkDecideResponse {
  const WorkDecideResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory WorkDecideResponse.fromJson(JsonMap json) => WorkDecideResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => WorkDecideResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final WorkDecideResponseData data;
}

/// The answer.
class WorkDecideResponseData {
  const WorkDecideResponseData({
    required this.state,
    this.formUrl,
    this.held,
  });

  factory WorkDecideResponseData.fromJson(JsonMap json) => WorkDecideResponseData(
    state: _need(json, 'state', _asString),
    formUrl: _maybe(json, 'formUrl', _asString),
    held: _maybe(json, 'held', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'state': state,
    if (formUrl != null) 'formUrl': formUrl,
    if (held != null) 'held': held,
  };

  final String state;

  /// Where the Mac opens the new-issue form.
  final String? formUrl;

  /// True when the decision waits for the user on the Mac.
  final bool? held;
}

/// How many items were stopped.
class WorkStopResponse {
  const WorkStopResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory WorkStopResponse.fromJson(JsonMap json) => WorkStopResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => WorkStopResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final WorkStopResponseData data;
}

/// The answer.
class WorkStopResponseData {
  const WorkStopResponseData({
    required this.stopped,
    this.held,
  });

  factory WorkStopResponseData.fromJson(JsonMap json) => WorkStopResponseData(
    stopped: _need(json, 'stopped', _asInt),
    held: _maybe(json, 'held', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'stopped': stopped,
    if (held != null) 'held': held,
  };

  final int stopped;
  final bool? held;
}

/// The outputs.
class WorkOutputsResponse {
  const WorkOutputsResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory WorkOutputsResponse.fromJson(JsonMap json) => WorkOutputsResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => WorkOutputsResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final WorkOutputsResponseData data;
}

/// The answer.
class WorkOutputsResponseData {
  const WorkOutputsResponseData({
    required this.outputs,
    required this.hasMore,
  });

  factory WorkOutputsResponseData.fromJson(JsonMap json) => WorkOutputsResponseData(
    outputs: _need(json, 'outputs', (Object? v) => _asList<WorkOutput>(v, (Object? e) => WorkOutput.fromJson(_asMap(e)))),
    hasMore: _need(json, 'hasMore', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'outputs': <Object?>[for (final WorkOutput e in outputs) e.toJson()],
    'hasMore': hasMore,
  };

  final List<WorkOutput> outputs;
  final bool hasMore;
}

/// The output's text.
class OutputGetResponse {
  const OutputGetResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory OutputGetResponse.fromJson(JsonMap json) => OutputGetResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => OutputGetResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final OutputGetResponseData data;
}

/// The answer.
class OutputGetResponseData {
  const OutputGetResponseData({
    required this.text,
    required this.truncated,
    this.output,
  });

  factory OutputGetResponseData.fromJson(JsonMap json) => OutputGetResponseData(
    text: _need(json, 'text', _asString),
    truncated: _need(json, 'truncated', _asBool),
    output: _maybe(json, 'output', (Object? v) => WorkOutput.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    'text': text,
    'truncated': truncated,
    if (output != null) 'output': output!.toJson(),
  };

  final String text;
  final bool truncated;
  final WorkOutput? output;
}

/// The proof of a build item.
class WorkProofRequest {
  const WorkProofRequest({
    this.id,
    this.op = 'work.proof',
    required this.itemId,
  });

  factory WorkProofRequest.fromJson(JsonMap json) => WorkProofRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    itemId: _need(json, 'itemId', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'itemId': itemId,
  };

  final Object? id;
  final String op;

  /// The item's id.
  final String itemId;
}

/// The proof of the item. An older Mac answers invalid; so does one with no proof for the item.
class WorkProofResponse {
  const WorkProofResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory WorkProofResponse.fromJson(JsonMap json) => WorkProofResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => WorkProofResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final WorkProofResponseData data;
}

/// The answer.
class WorkProofResponseData {
  const WorkProofResponseData({
    required this.proof,
  });

  factory WorkProofResponseData.fromJson(JsonMap json) => WorkProofResponseData(
    proof: _need(json, 'proof', (Object? v) => WorkProof.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    'proof': proof.toJson(),
  };

  final WorkProof proof;
}

/// A draft pull request of a build item.
class WorkPr {
  const WorkPr({
    this.number,
    this.url,
    this.draft,
  });

  factory WorkPr.fromJson(JsonMap json) => WorkPr(
    number: _maybe(json, 'number', _asInt),
    url: _maybe(json, 'url', _asString),
    draft: _maybe(json, 'draft', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    if (number != null) 'number': number,
    if (url != null) 'url': url,
    if (draft != null) 'draft': draft,
  };

  final int? number;

  /// A https://github.com link.
  final String? url;
  final bool? draft;
}

/// How many checks passed, failed and run.
class WorkCheckCounts {
  const WorkCheckCounts({
    this.passed,
    this.failed,
    this.running,
  });

  factory WorkCheckCounts.fromJson(JsonMap json) => WorkCheckCounts(
    passed: _maybe(json, 'passed', _asInt),
    failed: _maybe(json, 'failed', _asInt),
    running: _maybe(json, 'running', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    if (passed != null) 'passed': passed,
    if (failed != null) 'failed': failed,
    if (running != null) 'running': running,
  };

  final int? passed;
  final int? failed;
  final int? running;
}

/// How far a build item is: its counters, pull request and checks. Built by the Mac from typed fields.
class WorkProgress {
  const WorkProgress({
    this.state,
    this.detail,
    this.attempt,
    this.writerRuns,
    this.stepUps,
    this.fixRounds,
    this.reviewRounds,
    this.ciRounds,
    this.checkMs,
    this.units,
    this.head,
    this.pr,
    this.checks,
    this.parkedUntil,
    this.weekShare,
  });

  factory WorkProgress.fromJson(JsonMap json) => WorkProgress(
    state: _maybe(json, 'state', _asString),
    detail: _maybe(json, 'detail', _asString),
    attempt: _maybe(json, 'attempt', _asInt),
    writerRuns: _maybe(json, 'writerRuns', _asInt),
    stepUps: _maybe(json, 'stepUps', _asInt),
    fixRounds: _maybe(json, 'fixRounds', _asInt),
    reviewRounds: _maybe(json, 'reviewRounds', _asInt),
    ciRounds: _maybe(json, 'ciRounds', _asInt),
    checkMs: _maybe(json, 'checkMs', _asInt),
    units: _maybe(json, 'units', _asDouble),
    head: _maybe(json, 'head', _asString),
    pr: _maybe(json, 'pr', (Object? v) => WorkPr.fromJson(_asMap(v))),
    checks: _maybe(json, 'checks', (Object? v) => WorkCheckCounts.fromJson(_asMap(v))),
    parkedUntil: _maybe(json, 'parkedUntil', _asInt),
    weekShare: _maybe(json, 'weekShare', _asDouble),
  );

  JsonMap toJson() => <String, Object?>{
    if (state != null) 'state': state,
    if (detail != null) 'detail': detail,
    if (attempt != null) 'attempt': attempt,
    if (writerRuns != null) 'writerRuns': writerRuns,
    if (stepUps != null) 'stepUps': stepUps,
    if (fixRounds != null) 'fixRounds': fixRounds,
    if (reviewRounds != null) 'reviewRounds': reviewRounds,
    if (ciRounds != null) 'ciRounds': ciRounds,
    if (checkMs != null) 'checkMs': checkMs,
    if (units != null) 'units': units,
    if (head != null) 'head': head,
    if (pr != null) 'pr': pr!.toJson(),
    if (checks != null) 'checks': checks!.toJson(),
    if (parkedUntil != null) 'parkedUntil': parkedUntil,
    if (weekShare != null) 'weekShare': weekShare,
  };

  /// The board group.
  final String? state;

  /// The build step: writing, checking_repro, checking, preparing, fixing, step_up, reviewing, re_reviewing, publishing, ci, ready, limit, budget, wip, no_machine, low_disk, low_memory, slow_here, leftover, vault_off, needs_network, unsaved, ci_red, too_big, protected, repro_unclear or review_split. A word the phone doesn't know is shown as no step.
  final String? detail;
  final int? attempt;
  final int? writerRuns;
  final int? stepUps;
  final int? fixRounds;
  final int? reviewRounds;
  final int? ciRounds;

  /// Time spent in checks, in ms.
  final int? checkMs;
  final double? units;

  /// The branch's head commit.
  final String? head;
  final WorkPr? pr;
  final WorkCheckCounts? checks;

  /// When a parked item returns, in ms.
  final int? parkedUntil;

  /// The share of the week's limit used, from 0 to 1.
  final double? weekShare;
}

/// The proof of a build item: what the checks, the review and the zone found. Built by the Mac from typed fields.
class WorkProof {
  const WorkProof({
    this.item,
    this.issue,
    this.spec,
    this.base,
    this.head,
    this.commits,
    this.repro,
    this.checks,
    this.zone,
    this.scope,
    this.review,
    this.writer,
    this.cost,
    this.outputs,
  });

  factory WorkProof.fromJson(JsonMap json) => WorkProof(
    item: _maybe(json, 'item', _asString),
    issue: _maybe(json, 'issue', _asInt),
    spec: _maybe(json, 'spec', (Object? v) => WorkProofSpec.fromJson(_asMap(v))),
    base: _maybe(json, 'base', _asString),
    head: _maybe(json, 'head', _asString),
    commits: _maybe(json, 'commits', (Object? v) => _asList<WorkProofCommitsItem>(v, (Object? e) => WorkProofCommitsItem.fromJson(_asMap(e)))),
    repro: _maybe(json, 'repro', (Object? v) => WorkProofRepro.fromJson(_asMap(v))),
    checks: _maybe(json, 'checks', (Object? v) => _asList<WorkProofChecksItem>(v, (Object? e) => WorkProofChecksItem.fromJson(_asMap(e)))),
    zone: _maybe(json, 'zone', (Object? v) => WorkProofZone.fromJson(_asMap(v))),
    scope: _maybe(json, 'scope', (Object? v) => WorkProofScope.fromJson(_asMap(v))),
    review: _maybe(json, 'review', (Object? v) => WorkProofReview.fromJson(_asMap(v))),
    writer: _maybe(json, 'writer', (Object? v) => WorkProofWriter.fromJson(_asMap(v))),
    cost: _maybe(json, 'cost', (Object? v) => WorkProofCost.fromJson(_asMap(v))),
    outputs: _maybe(json, 'outputs', (Object? v) => _asList<String>(v, _asString)),
  );

  JsonMap toJson() => <String, Object?>{
    if (item != null) 'item': item,
    if (issue != null) 'issue': issue,
    if (spec != null) 'spec': spec!.toJson(),
    if (base != null) 'base': base,
    if (head != null) 'head': head,
    if (commits != null) 'commits': <Object?>[for (final WorkProofCommitsItem e in commits!) e.toJson()],
    if (repro != null) 'repro': repro!.toJson(),
    if (checks != null) 'checks': <Object?>[for (final WorkProofChecksItem e in checks!) e.toJson()],
    if (zone != null) 'zone': zone!.toJson(),
    if (scope != null) 'scope': scope!.toJson(),
    if (review != null) 'review': review!.toJson(),
    if (writer != null) 'writer': writer!.toJson(),
    if (cost != null) 'cost': cost!.toJson(),
    if (outputs != null) 'outputs': outputs,
  };

  final String? item;
  final int? issue;

  /// The spec the work answered.
  final WorkProofSpec? spec;
  final String? base;
  final String? head;
  final List<WorkProofCommitsItem>? commits;

  /// The new test on main and on the branch.
  final WorkProofRepro? repro;
  final List<WorkProofChecksItem>? checks;

  /// The protected-files check.
  final WorkProofZone? zone;

  /// The size of the change.
  final WorkProofScope? scope;

  /// The review.
  final WorkProofReview? review;

  /// Who wrote it.
  final WorkProofWriter? writer;

  /// What it cost.
  final WorkProofCost? cost;
  final List<String>? outputs;
}

/// The spec the work answered.
class WorkProofSpec {
  const WorkProofSpec({
    this.sha256,
  });

  factory WorkProofSpec.fromJson(JsonMap json) => WorkProofSpec(
    sha256: _maybe(json, 'sha256', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (sha256 != null) 'sha256': sha256,
  };

  final String? sha256;
}

/// A commit of the branch.
class WorkProofCommitsItem {
  const WorkProofCommitsItem({
    this.sha,
    this.role,
  });

  factory WorkProofCommitsItem.fromJson(JsonMap json) => WorkProofCommitsItem(
    sha: _maybe(json, 'sha', _asString),
    role: _maybe(json, 'role', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (sha != null) 'sha': sha,
    if (role != null) 'role': role,
  };

  final String? sha;

  /// test, fix, review_fix or ci_fix.
  final String? role;
}

/// The new test on main and on the branch.
class WorkProofRepro {
  const WorkProofRepro({
    this.main,
    this.branch,
  });

  factory WorkProofRepro.fromJson(JsonMap json) => WorkProofRepro(
    main: _maybe(json, 'main', (Object? v) => WorkProofReproMain.fromJson(_asMap(v))),
    branch: _maybe(json, 'branch', (Object? v) => WorkProofReproBranch.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (main != null) 'main': main!.toJson(),
    if (branch != null) 'branch': branch!.toJson(),
  };

  /// The test on main.
  final WorkProofReproMain? main;

  /// The test on the branch.
  final WorkProofReproBranch? branch;
}

/// The test on main.
class WorkProofReproMain {
  const WorkProofReproMain({
    this.sha,
    this.result,
    this.log,
  });

  factory WorkProofReproMain.fromJson(JsonMap json) => WorkProofReproMain(
    sha: _maybe(json, 'sha', _asString),
    result: _maybe(json, 'result', _asString),
    log: _maybe(json, 'log', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (sha != null) 'sha': sha,
    if (result != null) 'result': result,
    if (log != null) 'log': log,
  };

  final String? sha;

  /// pass, fail, skip or timeout.
  final String? result;
  final String? log;
}

/// The test on the branch.
class WorkProofReproBranch {
  const WorkProofReproBranch({
    this.sha,
    this.result,
    this.log,
  });

  factory WorkProofReproBranch.fromJson(JsonMap json) => WorkProofReproBranch(
    sha: _maybe(json, 'sha', _asString),
    result: _maybe(json, 'result', _asString),
    log: _maybe(json, 'log', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (sha != null) 'sha': sha,
    if (result != null) 'result': result,
    if (log != null) 'log': log,
  };

  final String? sha;

  /// pass, fail, skip or timeout.
  final String? result;
  final String? log;
}

/// One check.
class WorkProofChecksItem {
  const WorkProofChecksItem({
    this.kind,
    this.node,
    this.result,
    this.ms,
    this.log,
  });

  factory WorkProofChecksItem.fromJson(JsonMap json) => WorkProofChecksItem(
    kind: _maybe(json, 'kind', _asString),
    node: _maybe(json, 'node', _asString),
    result: _maybe(json, 'result', _asString),
    ms: _maybe(json, 'ms', _asInt),
    log: _maybe(json, 'log', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (kind != null) 'kind': kind,
    if (node != null) 'node': node,
    if (result != null) 'result': result,
    if (ms != null) 'ms': ms,
    if (log != null) 'log': log,
  };

  /// repro_main, repro_branch, full, docs, flutter or self_test.
  final String? kind;
  final String? node;

  /// pass, fail, skip or timeout.
  final String? result;
  final int? ms;
  final String? log;
}

/// The protected-files check.
class WorkProofZone {
  const WorkProofZone({
    this.result,
    this.protected,
  });

  factory WorkProofZone.fromJson(JsonMap json) => WorkProofZone(
    result: _maybe(json, 'result', _asString),
    protected: _maybe(json, 'protected', (Object? v) => _asList<String>(v, _asString)),
  );

  JsonMap toJson() => <String, Object?>{
    if (result != null) 'result': result,
    if (protected != null) 'protected': protected,
  };

  /// pass, fail, skip or timeout.
  final String? result;
  final List<String>? protected;
}

/// The size of the change.
class WorkProofScope {
  const WorkProofScope({
    this.files,
    this.lines,
  });

  factory WorkProofScope.fromJson(JsonMap json) => WorkProofScope(
    files: _maybe(json, 'files', _asInt),
    lines: _maybe(json, 'lines', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    if (files != null) 'files': files,
    if (lines != null) 'lines': lines,
  };

  final int? files;
  final int? lines;
}

/// The review.
class WorkProofReview {
  const WorkProofReview({
    this.model,
    this.verdict,
    this.rounds,
    this.findings,
  });

  factory WorkProofReview.fromJson(JsonMap json) => WorkProofReview(
    model: _maybe(json, 'model', _asString),
    verdict: _maybe(json, 'verdict', _asString),
    rounds: _maybe(json, 'rounds', _asInt),
    findings: _maybe(json, 'findings', (Object? v) => WorkProofReviewFindings.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (model != null) 'model': model,
    if (verdict != null) 'verdict': verdict,
    if (rounds != null) 'rounds': rounds,
    if (findings != null) 'findings': findings!.toJson(),
  };

  final String? model;

  /// merge or changes.
  final String? verdict;
  final int? rounds;

  /// Findings left.
  final WorkProofReviewFindings? findings;
}

/// Findings left.
class WorkProofReviewFindings {
  const WorkProofReviewFindings({
    this.must,
    this.should,
  });

  factory WorkProofReviewFindings.fromJson(JsonMap json) => WorkProofReviewFindings(
    must: _maybe(json, 'must', _asInt),
    should: _maybe(json, 'should', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    if (must != null) 'must': must,
    if (should != null) 'should': should,
  };

  final int? must;
  final int? should;
}

/// Who wrote it.
class WorkProofWriter {
  const WorkProofWriter({
    this.tool,
    this.model,
    this.effort,
    this.runs,
    this.stepUp,
  });

  factory WorkProofWriter.fromJson(JsonMap json) => WorkProofWriter(
    tool: _maybe(json, 'tool', _asString),
    model: _maybe(json, 'model', _asString),
    effort: _maybe(json, 'effort', _asString),
    runs: _maybe(json, 'runs', _asInt),
    stepUp: _maybe(json, 'stepUp', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    if (tool != null) 'tool': tool,
    if (model != null) 'model': model,
    if (effort != null) 'effort': effort,
    if (runs != null) 'runs': runs,
    if (stepUp != null) 'stepUp': stepUp,
  };

  final String? tool;
  final String? model;
  final String? effort;
  final int? runs;
  final bool? stepUp;
}

/// What it cost.
class WorkProofCost {
  const WorkProofCost({
    this.units,
    this.tokens,
  });

  factory WorkProofCost.fromJson(JsonMap json) => WorkProofCost(
    units: _maybe(json, 'units', _asDouble),
    tokens: _maybe(json, 'tokens', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    if (units != null) 'units': units,
    if (tokens != null) 'tokens': tokens,
  };

  final double? units;
  final int? tokens;
}

/// What a bot's grant card asks you to allow, as typed fields. The phone builds the lines in its own words.
class InboxGrant {
  const InboxGrant({
    this.bot,
    this.project,
    this.tools,
    this.paths,
    this.commands,
    this.network,
    this.publish,
    this.checks,
    this.writer,
    this.stepUp,
    this.expiresAt,
  });

  factory InboxGrant.fromJson(JsonMap json) => InboxGrant(
    bot: _maybe(json, 'bot', _asString),
    project: _maybe(json, 'project', _asString),
    tools: _maybe(json, 'tools', (Object? v) => _asList<String>(v, _asString)),
    paths: _maybe(json, 'paths', (Object? v) => _asList<String>(v, _asString)),
    commands: _maybe(json, 'commands', (Object? v) => _asList<String>(v, _asString)),
    network: _maybe(json, 'network', _asBool),
    publish: _maybe(json, 'publish', (Object? v) => _asList<String>(v, _asString)),
    checks: _maybe(json, 'checks', _asBool),
    writer: _maybe(json, 'writer', (Object? v) => InboxGrantWriter.fromJson(_asMap(v))),
    stepUp: _maybe(json, 'stepUp', (Object? v) => InboxGrantStepUp.fromJson(_asMap(v))),
    expiresAt: _maybe(json, 'expiresAt', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    if (bot != null) 'bot': bot,
    if (project != null) 'project': project,
    if (tools != null) 'tools': tools,
    if (paths != null) 'paths': paths,
    if (commands != null) 'commands': commands,
    if (network != null) 'network': network,
    if (publish != null) 'publish': publish,
    if (checks != null) 'checks': checks,
    if (writer != null) 'writer': writer!.toJson(),
    if (stepUp != null) 'stepUp': stepUp!.toJson(),
    if (expiresAt != null) 'expiresAt': expiresAt,
  };

  final String? bot;
  final String? project;
  final List<String>? tools;
  final List<String>? paths;
  final List<String>? commands;
  final bool? network;

  /// push, draft_pr, ready, issue, child, label, unlabel or comment.
  final List<String>? publish;

  /// True when the bot may run checks on your machines.
  final bool? checks;

  /// The model that writes.
  final InboxGrantWriter? writer;

  /// The stronger model it may step up to.
  final InboxGrantStepUp? stepUp;

  /// When the grant ends, in ms. Zero or missing means it does not end.
  final int? expiresAt;
}

/// The model that writes.
class InboxGrantWriter {
  const InboxGrantWriter({
    this.tool,
    this.model,
    this.effort,
  });

  factory InboxGrantWriter.fromJson(JsonMap json) => InboxGrantWriter(
    tool: _maybe(json, 'tool', _asString),
    model: _maybe(json, 'model', _asString),
    effort: _maybe(json, 'effort', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (tool != null) 'tool': tool,
    if (model != null) 'model': model,
    if (effort != null) 'effort': effort,
  };

  final String? tool;
  final String? model;
  final String? effort;
}

/// The stronger model it may step up to.
class InboxGrantStepUp {
  const InboxGrantStepUp({
    this.tool,
    this.model,
    this.effort,
  });

  factory InboxGrantStepUp.fromJson(JsonMap json) => InboxGrantStepUp(
    tool: _maybe(json, 'tool', _asString),
    model: _maybe(json, 'model', _asString),
    effort: _maybe(json, 'effort', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (tool != null) 'tool': tool,
    if (model != null) 'model': model,
    if (effort != null) 'effort': effort,
  };

  final String? tool;
  final String? model;
  final String? effort;
}

/// What a Verifier card would post on GitHub, as typed fields: the phone shows them read only, and Send posts exactly this.
class InboxVerdict {
  const InboxVerdict({
    this.repo,
    this.number,
    this.url,
    this.outcome,
    this.trust,
    this.confidence,
    this.comment,
    this.slot,
    this.status,
    this.label,
    this.closes,
    this.editable,
  });

  factory InboxVerdict.fromJson(JsonMap json) => InboxVerdict(
    repo: _maybe(json, 'repo', _asString),
    number: _maybe(json, 'number', _asInt),
    url: _maybe(json, 'url', _asString),
    outcome: _maybe(json, 'outcome', _asString),
    trust: _maybe(json, 'trust', _asString),
    confidence: _maybe(json, 'confidence', _asString),
    comment: _maybe(json, 'comment', _asString),
    slot: _maybe(json, 'slot', _asString),
    status: _maybe(json, 'status', _asString),
    label: _maybe(json, 'label', _asString),
    closes: _maybe(json, 'closes', _asBool),
    editable: _maybe(json, 'editable', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    if (repo != null) 'repo': repo,
    if (number != null) 'number': number,
    if (url != null) 'url': url,
    if (outcome != null) 'outcome': outcome,
    if (trust != null) 'trust': trust,
    if (confidence != null) 'confidence': confidence,
    if (comment != null) 'comment': comment,
    if (slot != null) 'slot': slot,
    if (status != null) 'status': status,
    if (label != null) 'label': label,
    if (closes != null) 'closes': closes,
    if (editable != null) 'editable': editable,
  };

  /// owner/repository.
  final String? repo;

  /// The issue's number.
  final int? number;

  /// The issue's page on GitHub.
  final String? url;

  /// duplicate, reproduced, not_reproduced, needs_details, fits or no_fit; a phone shows an outcome it doesn't know as it is.
  final String? outcome;

  /// collaborator or stranger: who wrote the issue.
  final String? trust;

  /// high when code checked the evidence, else low.
  final String? confidence;

  /// The comment text Send posts.
  final String? comment;

  /// The part of the comment that may be changed: the duplicate's number, the test's name, the missing details or the reason. bots.verdictEdit replaces only this part; the rest of the comment stays.
  final String? slot;

  /// The issue Status Send moves it to; missing when it stays.
  final String? status;

  /// The label Send adds; missing when none.
  final String? label;

  /// True when Send closes the issue as not planned.
  final bool? closes;

  /// True when the comment's slot may be changed before Send: on the Mac, or from the phone with bots.verdictEdit.
  final bool? editable;
}

/// Stops every personal bot's running turn on this Mac. Needs only the bridge, like work.stop.
class BotsStopAllRequest {
  const BotsStopAllRequest({
    this.id,
    this.op = 'bots.stopAll',
    this.key,
  });

  factory BotsStopAllRequest.fromJson(JsonMap json) => BotsStopAllRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    key: _maybe(json, 'key', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    if (key != null) 'key': key,
  };

  final Object? id;
  final String op;
  final String? key;
}

/// How many turns were stopped. An older Mac answers invalid.
class BotsStopAllResponse {
  const BotsStopAllResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory BotsStopAllResponse.fromJson(JsonMap json) => BotsStopAllResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => BotsStopAllResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final BotsStopAllResponseData data;
}

/// The answer.
class BotsStopAllResponseData {
  const BotsStopAllResponseData({
    required this.stopped,
  });

  factory BotsStopAllResponseData.fromJson(JsonMap json) => BotsStopAllResponseData(
    stopped: _need(json, 'stopped', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'stopped': stopped,
  };

  final int stopped;
}

/// One line the bot remembers.
class BotMemoryEntry {
  const BotMemoryEntry({
    required this.id,
    required this.text,
    this.core,
    this.at,
  });

  factory BotMemoryEntry.fromJson(JsonMap json) => BotMemoryEntry(
    id: _need(json, 'id', _asString),
    text: _need(json, 'text', _asString),
    core: _maybe(json, 'core', _asBool),
    at: _maybe(json, 'at', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    'text': text,
    if (core != null) 'core': core,
    if (at != null) 'at': at,
  };

  final String id;
  final String text;
  final bool? core;
  final int? at;
}

/// One ended conversation or routine run the bot remembers, newest first.
class BotEpisode {
  const BotEpisode({
    required this.id,
    required this.when,
    this.ended,
    this.turns,
    this.title,
    this.marks,
    this.pinned,
  });

  factory BotEpisode.fromJson(JsonMap json) => BotEpisode(
    id: _need(json, 'id', _asString),
    when: _need(json, 'when', _asInt),
    ended: _maybe(json, 'ended', _asInt),
    turns: _maybe(json, 'turns', _asInt),
    title: _maybe(json, 'title', _asString),
    marks: _maybe(json, 'marks', (Object? v) => _asList<String>(v, _asString)),
    pinned: _maybe(json, 'pinned', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    'when': when,
    if (ended != null) 'ended': ended,
    if (turns != null) 'turns': turns,
    if (title != null) 'title': title,
    if (marks != null) 'marks': marks,
    if (pinned != null) 'pinned': pinned,
  };

  final String id;
  final int when;
  final int? ended;
  final int? turns;
  final String? title;
  final List<String>? marks;
  final bool? pinned;
}

/// What a personal bot remembers: its memory lines and its episodes.
class BotsMemoryRequest {
  const BotsMemoryRequest({
    this.id,
    this.op = 'bots.memory',
    required this.bot,
    this.organization,
  });

  factory BotsMemoryRequest.fromJson(JsonMap json) => BotsMemoryRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    bot: _need(json, 'bot', _asString),
    organization: _maybe(json, 'organization', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'bot': bot,
    if (organization != null) 'organization': organization,
  };

  final Object? id;
  final String op;

  /// The personal bot's name.
  final String bot;

  /// The bot's organization; Personal when left out.
  final String? organization;
}

/// The bot's memory. An older Mac answers invalid.
class BotsMemoryResponse {
  const BotsMemoryResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory BotsMemoryResponse.fromJson(JsonMap json) => BotsMemoryResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => BotsMemoryResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final BotsMemoryResponseData data;
}

/// The answer.
class BotsMemoryResponseData {
  const BotsMemoryResponseData({
    required this.bot,
    required this.entries,
    required this.episodes,
  });

  factory BotsMemoryResponseData.fromJson(JsonMap json) => BotsMemoryResponseData(
    bot: _need(json, 'bot', _asString),
    entries: _need(json, 'entries', (Object? v) => _asList<BotMemoryEntry>(v, (Object? e) => BotMemoryEntry.fromJson(_asMap(e)))),
    episodes: _need(json, 'episodes', (Object? v) => _asList<BotEpisode>(v, (Object? e) => BotEpisode.fromJson(_asMap(e)))),
  );

  JsonMap toJson() => <String, Object?>{
    'bot': bot,
    'entries': <Object?>[for (final BotMemoryEntry e in entries) e.toJson()],
    'episodes': <Object?>[for (final BotEpisode e in episodes) e.toJson()],
  };

  final String bot;
  final List<BotMemoryEntry> entries;
  final List<BotEpisode> episodes;
}

/// One step of a bot's journal.
class BotJournalStep {
  const BotJournalStep({
    required this.at,
    this.run,
    this.trigger,
    required this.step,
    this.label,
  });

  factory BotJournalStep.fromJson(JsonMap json) => BotJournalStep(
    at: _need(json, 'at', _asInt),
    run: _maybe(json, 'run', _asString),
    trigger: _maybe(json, 'trigger', _asString),
    step: _need(json, 'step', _asString),
    label: _maybe(json, 'label', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'at': at,
    if (run != null) 'run': run,
    if (trigger != null) 'trigger': trigger,
    'step': step,
    if (label != null) 'label': label,
  };

  final int at;
  final String? run;
  final String? trigger;
  final String step;
  final String? label;
}

/// One day of a personal bot's journal.
class BotsJournalRequest {
  const BotsJournalRequest({
    this.id,
    this.op = 'bots.journal',
    required this.bot,
    this.organization,
    this.day,
  });

  factory BotsJournalRequest.fromJson(JsonMap json) => BotsJournalRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    bot: _need(json, 'bot', _asString),
    organization: _maybe(json, 'organization', _asString),
    day: _maybe(json, 'day', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'bot': bot,
    if (organization != null) 'organization': organization,
    if (day != null) 'day': day,
  };

  final Object? id;
  final String op;

  /// The personal bot's name.
  final String bot;

  /// The bot's organization; Personal when left out.
  final String? organization;

  /// YYYY-MM-DD; today when left out.
  final String? day;
}

/// The day's steps and the days kept. An older Mac answers invalid.
class BotsJournalResponse {
  const BotsJournalResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory BotsJournalResponse.fromJson(JsonMap json) => BotsJournalResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => BotsJournalResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final BotsJournalResponseData data;
}

/// The answer.
class BotsJournalResponseData {
  const BotsJournalResponseData({
    required this.bot,
    required this.day,
    this.days,
    required this.steps,
  });

  factory BotsJournalResponseData.fromJson(JsonMap json) => BotsJournalResponseData(
    bot: _need(json, 'bot', _asString),
    day: _need(json, 'day', _asString),
    days: _maybe(json, 'days', (Object? v) => _asList<String>(v, _asString)),
    steps: _need(json, 'steps', (Object? v) => _asList<BotJournalStep>(v, (Object? e) => BotJournalStep.fromJson(_asMap(e)))),
  );

  JsonMap toJson() => <String, Object?>{
    'bot': bot,
    'day': day,
    if (days != null) 'days': days,
    'steps': <Object?>[for (final BotJournalStep e in steps) e.toJson()],
  };

  final String bot;
  final String day;
  final List<String>? days;
  final List<BotJournalStep> steps;
}

/// One Vault entry a personal bot may use through one connector. Never a value.
class BotSecretRule {
  const BotSecretRule({
    required this.entry,
    required this.connector,
    this.owner,
    this.until,
    this.lastUse,
    this.usesThisWeek = 0,
    this.ownerTurnsOnly = false,
    this.tainted = false,
  });

  factory BotSecretRule.fromJson(JsonMap json) => BotSecretRule(
    entry: _need(json, 'entry', _asString),
    connector: _need(json, 'connector', _asString),
    owner: _maybe(json, 'owner', _asString),
    until: _maybe(json, 'until', _asDouble),
    lastUse: _maybe(json, 'lastUse', _asDouble),
    usesThisWeek: _maybe(json, 'usesThisWeek', _asInt) ?? 0,
    ownerTurnsOnly: _maybe(json, 'ownerTurnsOnly', _asBool) ?? false,
    tainted: _maybe(json, 'tainted', _asBool) ?? false,
  );

  JsonMap toJson() => <String, Object?>{
    'entry': entry,
    'connector': connector,
    if (owner != null) 'owner': owner,
    if (until != null) 'until': until,
    if (lastUse != null) 'lastUse': lastUse,
    'usesThisWeek': usesThisWeek,
    'ownerTurnsOnly': ownerTurnsOnly,
    'tainted': tainted,
  };

  /// The Vault entry's name.
  final String entry;

  /// notion or gmail.
  final String connector;

  /// personal, bot (the bot owns it) or organization.
  final String? owner;

  /// When the use ends, ms since the epoch. Left out when it lasts until revoked.
  final double? until;

  /// The last use, ms since the epoch.
  final double? lastUse;
  final int usesThisWeek;

  /// Only in turns the owner started.
  final bool ownerTurnsOnly;

  /// A run that read outside text used it.
  final bool tainted;
}

/// The Vault entries a personal bot may use, with who owns each and how it was used. Read only.
class BotsSecretsRequest {
  const BotsSecretsRequest({
    this.id,
    this.op = 'bots.secrets',
    required this.bot,
    this.organization,
  });

  factory BotsSecretsRequest.fromJson(JsonMap json) => BotsSecretsRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    bot: _need(json, 'bot', _asString),
    organization: _maybe(json, 'organization', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'bot': bot,
    if (organization != null) 'organization': organization,
  };

  final Object? id;
  final String op;

  /// The personal bot's name.
  final String bot;

  /// The bot's organization; Personal when left out.
  final String? organization;
}

/// The bot's secret rules. An older Mac answers invalid.
class BotsSecretsResponse {
  const BotsSecretsResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory BotsSecretsResponse.fromJson(JsonMap json) => BotsSecretsResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => BotsSecretsResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final BotsSecretsResponseData data;
}

/// The answer.
class BotsSecretsResponseData {
  const BotsSecretsResponseData({
    required this.bot,
    required this.rules,
    this.owned,
  });

  factory BotsSecretsResponseData.fromJson(JsonMap json) => BotsSecretsResponseData(
    bot: _need(json, 'bot', _asString),
    rules: _need(json, 'rules', (Object? v) => _asList<BotSecretRule>(v, (Object? e) => BotSecretRule.fromJson(_asMap(e)))),
    owned: _maybe(json, 'owned', (Object? v) => _asList<String>(v, _asString)),
  );

  JsonMap toJson() => <String, Object?>{
    'bot': bot,
    'rules': <Object?>[for (final BotSecretRule e in rules) e.toJson()],
    if (owned != null) 'owned': owned,
  };

  final String bot;
  final List<BotSecretRule> rules;

  /// Entries the bot owns.
  final List<String>? owned;
}

/// Ends a personal bot's use of one Vault entry, or of all of them when entry is left out, and stops its connectors. Needs only the bridge, like bots.stopAll; written to remote-log.jsonl.
class BotsSecretsRevokeRequest {
  const BotsSecretsRevokeRequest({
    this.id,
    this.op = 'bots.secrets.revoke',
    required this.bot,
    this.entry,
    this.organization,
    this.key,
  });

  factory BotsSecretsRevokeRequest.fromJson(JsonMap json) => BotsSecretsRevokeRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    bot: _need(json, 'bot', _asString),
    entry: _maybe(json, 'entry', _asString),
    organization: _maybe(json, 'organization', _asString),
    key: _maybe(json, 'key', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'bot': bot,
    if (entry != null) 'entry': entry,
    if (organization != null) 'organization': organization,
    if (key != null) 'key': key,
  };

  final Object? id;
  final String op;

  /// The personal bot's name.
  final String bot;

  /// The Vault entry; all of the bot's entries when left out.
  final String? entry;

  /// The bot's organization; Personal when left out.
  final String? organization;
  final String? key;
}

/// How many uses ended. An older Mac answers invalid.
class BotsSecretsRevokeResponse {
  const BotsSecretsRevokeResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory BotsSecretsRevokeResponse.fromJson(JsonMap json) => BotsSecretsRevokeResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => BotsSecretsRevokeResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final BotsSecretsRevokeResponseData data;
}

/// The answer.
class BotsSecretsRevokeResponseData {
  const BotsSecretsRevokeResponseData({
    required this.revoked,
  });

  factory BotsSecretsRevokeResponseData.fromJson(JsonMap json) => BotsSecretsRevokeResponseData(
    revoked: _need(json, 'revoked', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'revoked': revoked,
  };

  final int revoked;
}

/// What a media item is. A value the phone doesn't know is shown as a file.
enum MediaKind {
  image('image'),
  audio('audio'),
  video('video'),
  file('file'),
  unknown('unknown');

  const MediaKind(this.wire);

  /// The value on the wire.
  final String wire;

  /// The case for a wire value; [unknown] for one this version does not know.
  static MediaKind parse(String raw) {
    for (final MediaKind value in MediaKind.values) {
      if (value.wire == raw) return value;
    }
    return MediaKind.unknown;
  }
}

/// Additive. A media item a personal bot made or received. Only this description travels in the chat; the bytes come from media.thumb and media.get.
class MediaRef {
  const MediaRef({
    required this.id,
    required this.kind,
    required this.mime,
    required this.size,
    this.width,
    this.height,
    this.durationMs,
    this.thumbId,
    required this.name,
    this.aiGenerated = false,
    this.bot,
  });

  factory MediaRef.fromJson(JsonMap json) => MediaRef(
    id: _need(json, 'id', _asString),
    kind: _need(json, 'kind', (Object? v) => MediaKind.parse(_asString(v))),
    mime: _need(json, 'mime', _asString),
    size: _need(json, 'size', _asInt),
    width: _maybe(json, 'width', _asInt),
    height: _maybe(json, 'height', _asInt),
    durationMs: _maybe(json, 'durationMs', _asInt),
    thumbId: _maybe(json, 'thumbId', _asString),
    name: _need(json, 'name', _asString),
    aiGenerated: _maybe(json, 'aiGenerated', _asBool) ?? false,
    bot: _maybe(json, 'bot', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    'kind': kind.wire,
    'mime': mime,
    'size': size,
    if (width != null) 'width': width,
    if (height != null) 'height': height,
    if (durationMs != null) 'durationMs': durationMs,
    if (thumbId != null) 'thumbId': thumbId,
    'name': name,
    'aiGenerated': aiGenerated,
    if (bot != null) 'bot': bot,
  };

  final String id;
  final MediaKind kind;

  /// Read from the bytes, never from the name.
  final String mime;

  /// Bytes of the original.
  final int size;
  final int? width;
  final int? height;
  final int? durationMs;

  /// Absent when the item has no thumbnail; the phone shows an icon.
  final String? thumbId;
  final String name;

  /// Made by a generator. Shown as a label on the tile.
  final bool aiGenerated;

  /// The personal bot that keeps the item, for media.thumb and media.get. Added with turn media; older Macs leave it out.
  final String? bot;
}

/// A personal bot's media, newest first.
class MediaListRequest {
  const MediaListRequest({
    this.id,
    this.op = 'media.list',
    required this.bot,
    this.organization,
    this.kind,
  });

  factory MediaListRequest.fromJson(JsonMap json) => MediaListRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    bot: _need(json, 'bot', _asString),
    organization: _maybe(json, 'organization', _asString),
    kind: _maybe(json, 'kind', (Object? v) => MediaKind.parse(_asString(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'bot': bot,
    if (organization != null) 'organization': organization,
    if (kind != null) 'kind': kind!.wire,
  };

  final Object? id;
  final String op;

  /// The personal bot's name.
  final String bot;

  /// The bot's organization; Personal when left out.
  final String? organization;
  final MediaKind? kind;
}

/// The bot's media and its storage. An older Mac answers invalid.
class MediaListResponse {
  const MediaListResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory MediaListResponse.fromJson(JsonMap json) => MediaListResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => MediaListResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final MediaListResponseData data;
}

/// The answer.
class MediaListResponseData {
  const MediaListResponseData({
    required this.bot,
    required this.items,
    this.usedBytes,
    this.maxBytes,
  });

  factory MediaListResponseData.fromJson(JsonMap json) => MediaListResponseData(
    bot: _need(json, 'bot', _asString),
    items: _need(json, 'items', (Object? v) => _asList<MediaRef>(v, (Object? e) => MediaRef.fromJson(_asMap(e)))),
    usedBytes: _maybe(json, 'usedBytes', _asInt),
    maxBytes: _maybe(json, 'maxBytes', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'bot': bot,
    'items': <Object?>[for (final MediaRef e in items) e.toJson()],
    if (usedBytes != null) 'usedBytes': usedBytes,
    if (maxBytes != null) 'maxBytes': maxBytes,
  };

  final String bot;
  final List<MediaRef> items;
  final int? usedBytes;
  final int? maxBytes;
}

/// A media item's thumbnail, whole.
class MediaThumbRequest {
  const MediaThumbRequest({
    this.id,
    this.op = 'media.thumb',
    required this.bot,
    this.organization,
    required this.mediaId,
    this.size,
  });

  factory MediaThumbRequest.fromJson(JsonMap json) => MediaThumbRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    bot: _need(json, 'bot', _asString),
    organization: _maybe(json, 'organization', _asString),
    mediaId: _need(json, 'mediaId', _asString),
    size: _maybe(json, 'size', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'bot': bot,
    if (organization != null) 'organization': organization,
    'mediaId': mediaId,
    if (size != null) 'size': size,
  };

  final Object? id;
  final String op;

  /// The personal bot's name.
  final String bot;

  /// The bot's organization; Personal when left out.
  final String? organization;
  final String mediaId;

  /// 256 or 1024; the smallest when left out.
  final int? size;
}

/// The thumbnail as base64 WebP. An older Mac answers invalid.
class MediaThumbResponse {
  const MediaThumbResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory MediaThumbResponse.fromJson(JsonMap json) => MediaThumbResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => MediaThumbResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final MediaThumbResponseData data;
}

/// The answer.
class MediaThumbResponseData {
  const MediaThumbResponseData({
    required this.mediaId,
    this.size,
    required this.mime,
    required this.data,
  });

  factory MediaThumbResponseData.fromJson(JsonMap json) => MediaThumbResponseData(
    mediaId: _need(json, 'mediaId', _asString),
    size: _maybe(json, 'size', _asInt),
    mime: _need(json, 'mime', _asString),
    data: _need(json, 'data', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'mediaId': mediaId,
    if (size != null) 'size': size,
    'mime': mime,
    'data': data,
  };

  final String mediaId;
  final int? size;
  final String mime;

  /// Base64.
  final String data;
}

/// A part of a media item's bytes. Ask again from the next offset to resume.
class MediaGetRequest {
  const MediaGetRequest({
    this.id,
    this.op = 'media.get',
    required this.bot,
    this.organization,
    required this.mediaId,
    this.offset = 0,
    required this.length,
  });

  factory MediaGetRequest.fromJson(JsonMap json) => MediaGetRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    bot: _need(json, 'bot', _asString),
    organization: _maybe(json, 'organization', _asString),
    mediaId: _need(json, 'mediaId', _asString),
    offset: _maybe(json, 'offset', _asInt) ?? 0,
    length: _need(json, 'length', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'bot': bot,
    if (organization != null) 'organization': organization,
    'mediaId': mediaId,
    'offset': offset,
    'length': length,
  };

  final Object? id;
  final String op;

  /// The personal bot's name.
  final String bot;

  /// The bot's organization; Personal when left out.
  final String? organization;
  final String mediaId;
  final int offset;

  /// At most 262144.
  final int length;
}

/// The part, the total size and the SHA-256 of the whole item, so the phone resumes and checks. An older Mac answers invalid.
class MediaGetResponse {
  const MediaGetResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory MediaGetResponse.fromJson(JsonMap json) => MediaGetResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => MediaGetResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final MediaGetResponseData data;
}

/// The answer.
class MediaGetResponseData {
  const MediaGetResponseData({
    required this.mediaId,
    required this.offset,
    required this.total,
    required this.sha256,
    required this.eof,
    required this.data,
  });

  factory MediaGetResponseData.fromJson(JsonMap json) => MediaGetResponseData(
    mediaId: _need(json, 'mediaId', _asString),
    offset: _need(json, 'offset', _asInt),
    total: _need(json, 'total', _asInt),
    sha256: _need(json, 'sha256', _asString),
    eof: _need(json, 'eof', _asBool),
    data: _need(json, 'data', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'mediaId': mediaId,
    'offset': offset,
    'total': total,
    'sha256': sha256,
    'eof': eof,
    'data': data,
  };

  final String mediaId;
  final int offset;
  final int total;
  final String sha256;
  final bool eof;

  /// Base64.
  final String data;
}

/// The thing the action changes: kind mail (to, cc, subject, body), table (columns, rows) or text (text).
class BotActionPayload {
  const BotActionPayload({
    required this.kind,
    this.to,
    this.cc,
    this.subject,
    this.body,
    this.columns,
    this.rows,
    this.text,
  });

  factory BotActionPayload.fromJson(JsonMap json) => BotActionPayload(
    kind: _need(json, 'kind', _asString),
    to: _maybe(json, 'to', (Object? v) => _asList<String>(v, _asString)),
    cc: _maybe(json, 'cc', (Object? v) => _asList<String>(v, _asString)),
    subject: _maybe(json, 'subject', _asString),
    body: _maybe(json, 'body', _asString),
    columns: _maybe(json, 'columns', (Object? v) => _asList<String>(v, _asString)),
    rows: _maybe(json, 'rows', (Object? v) => _asList<List<String>>(v, (Object? e) => _asList<String>(e, _asString))),
    text: _maybe(json, 'text', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    'kind': kind,
    if (to != null) 'to': to,
    if (cc != null) 'cc': cc,
    if (subject != null) 'subject': subject,
    if (body != null) 'body': body,
    if (columns != null) 'columns': columns,
    if (rows != null) 'rows': rows,
    if (text != null) 'text': text,
  };

  final String kind;
  final List<String>? to;
  final List<String>? cc;
  final String? subject;
  final String? body;
  final List<String>? columns;
  final List<List<String>>? rows;
  final String? text;
}

/// An advisory judge from another model family on a routine draft.
class BotActionVerdict {
  const BotActionVerdict({
    required this.judge,
    required this.family,
    required this.issues,
    this.notes,
  });

  factory BotActionVerdict.fromJson(JsonMap json) => BotActionVerdict(
    judge: _need(json, 'judge', _asString),
    family: _need(json, 'family', _asString),
    issues: _need(json, 'issues', _asInt),
    notes: _maybe(json, 'notes', (Object? v) => _asList<String>(v, _asString)),
  );

  JsonMap toJson() => <String, Object?>{
    'judge': judge,
    'family': family,
    'issues': issues,
    if (notes != null) 'notes': notes,
  };

  final String judge;
  final String family;
  final int issues;
  final List<String>? notes;
}

/// One action of a personal bot: a card that waits for the owner, or a draft.
class BotActionCard {
  const BotActionCard({
    required this.id,
    required this.tool,
    required this.actionClass,
    this.target,
    this.payload,
    this.payloadSha256,
    this.initiator,
    this.tainted,
    this.private,
    this.chat,
    this.plan,
    this.verdict,
    this.judged,
    required this.state,
    this.why,
    this.at,
    this.expires,
  });

  factory BotActionCard.fromJson(JsonMap json) => BotActionCard(
    id: _need(json, 'id', _asString),
    tool: _need(json, 'tool', _asString),
    actionClass: _need(json, 'actionClass', _asString),
    target: _maybe(json, 'target', _asString),
    payload: _maybe(json, 'payload', (Object? v) => BotActionPayload.fromJson(_asMap(v))),
    payloadSha256: _maybe(json, 'payloadSha256', _asString),
    initiator: _maybe(json, 'initiator', _asString),
    tainted: _maybe(json, 'tainted', _asBool),
    private: _maybe(json, 'private', _asBool),
    chat: _maybe(json, 'chat', _asString),
    plan: _maybe(json, 'plan', _asString),
    verdict: _maybe(json, 'verdict', (Object? v) => BotActionVerdict.fromJson(_asMap(v))),
    judged: _maybe(json, 'judged', _asBool),
    state: _need(json, 'state', _asString),
    why: _maybe(json, 'why', _asString),
    at: _maybe(json, 'at', _asInt),
    expires: _maybe(json, 'expires', _asInt),
  );

  JsonMap toJson() => <String, Object?>{
    'id': id,
    'tool': tool,
    'actionClass': actionClass,
    if (target != null) 'target': target,
    if (payload != null) 'payload': payload!.toJson(),
    if (payloadSha256 != null) 'payloadSha256': payloadSha256,
    if (initiator != null) 'initiator': initiator,
    if (tainted != null) 'tainted': tainted,
    if (private != null) 'private': private,
    if (chat != null) 'chat': chat,
    if (plan != null) 'plan': plan,
    if (verdict != null) 'verdict': verdict!.toJson(),
    if (judged != null) 'judged': judged,
    'state': state,
    if (why != null) 'why': why,
    if (at != null) 'at': at,
    if (expires != null) 'expires': expires,
  };

  final String id;
  final String tool;

  /// read, read_private, read_untrusted, write_own, draft, send, destroy, generate or spend.
  final String actionClass;
  final String? target;
  final BotActionPayload? payload;

  /// The hash of the payload shown. Send it back as expectedSha256 with an answer.
  final String? payloadSha256;

  /// owner, routine, agent, child or outside.
  final String? initiator;
  final bool? tainted;
  final bool? private;
  final String? chat;
  final String? plan;
  final BotActionVerdict? verdict;
  final bool? judged;

  /// pending, draft, sending, sent, denied, failed or expired.
  final String state;
  final String? why;
  final int? at;
  final int? expires;
}

/// A personal bot's open action cards and drafts.
class BotsActionsRequest {
  const BotsActionsRequest({
    this.id,
    this.op = 'bots.actions',
    required this.bot,
    this.organization,
  });

  factory BotsActionsRequest.fromJson(JsonMap json) => BotsActionsRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    bot: _need(json, 'bot', _asString),
    organization: _maybe(json, 'organization', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'bot': bot,
    if (organization != null) 'organization': organization,
  };

  final Object? id;
  final String op;

  /// The personal bot's name.
  final String bot;

  /// The bot's organization; Personal when left out.
  final String? organization;
}

/// The bot's open actions. An older Mac answers invalid.
class BotsActionsResponse {
  const BotsActionsResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory BotsActionsResponse.fromJson(JsonMap json) => BotsActionsResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => BotsActionsResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final BotsActionsResponseData data;
}

/// The answer.
class BotsActionsResponseData {
  const BotsActionsResponseData({
    this.bot,
    this.actions,
  });

  factory BotsActionsResponseData.fromJson(JsonMap json) => BotsActionsResponseData(
    bot: _maybe(json, 'bot', _asString),
    actions: _maybe(json, 'actions', (Object? v) => _asList<BotActionCard>(v, (Object? e) => BotActionCard.fromJson(_asMap(e)))),
  );

  JsonMap toJson() => <String, Object?>{
    if (bot != null) 'bot': bot,
    if (actions != null) 'actions': <Object?>[for (final BotActionCard e in actions!) e.toJson()],
  };

  final String? bot;
  final List<BotActionCard>? actions;
}

/// The owner answers an action card. The phone answers only allow_once, edit or deny; the Mac refuses allow_chat from the phone, so it never sets a grant.
class BotsActionDecideRequest {
  const BotsActionDecideRequest({
    this.id,
    this.op = 'bots.actionDecide',
    required this.bot,
    this.organization,
    required this.actionId,
    required this.answer,
    this.payload,
    this.expectedSha256,
  });

  factory BotsActionDecideRequest.fromJson(JsonMap json) => BotsActionDecideRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    bot: _need(json, 'bot', _asString),
    organization: _maybe(json, 'organization', _asString),
    actionId: _need(json, 'actionId', _asString),
    answer: _need(json, 'answer', _asString),
    payload: _maybe(json, 'payload', (Object? v) => BotActionPayload.fromJson(_asMap(v))),
    expectedSha256: _maybe(json, 'expectedSha256', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'bot': bot,
    if (organization != null) 'organization': organization,
    'actionId': actionId,
    'answer': answer,
    if (payload != null) 'payload': payload!.toJson(),
    if (expectedSha256 != null) 'expectedSha256': expectedSha256,
  };

  final Object? id;
  final String op;

  /// The personal bot's name.
  final String bot;

  /// The bot's organization; Personal when left out.
  final String? organization;
  final String actionId;
  final String answer;
  final BotActionPayload? payload;

  /// The payloadSha256 of the card the owner read. An allow without it, or with an older one, is refused as stale.
  final String? expectedSha256;
}

/// The action after the answer. An older Mac answers invalid.
class BotsActionDecideResponse {
  const BotsActionDecideResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory BotsActionDecideResponse.fromJson(JsonMap json) => BotsActionDecideResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => BotsActionDecideResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final BotsActionDecideResponseData data;
}

/// The answer.
class BotsActionDecideResponseData {
  const BotsActionDecideResponseData({
    this.action,
    this.paused,
  });

  factory BotsActionDecideResponseData.fromJson(JsonMap json) => BotsActionDecideResponseData(
    action: _maybe(json, 'action', (Object? v) => BotActionCard.fromJson(_asMap(v))),
    paused: _maybe(json, 'paused', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    if (action != null) 'action': action!.toJson(),
    if (paused != null) 'paused': paused,
  };

  final BotActionCard? action;
  final bool? paused;
}

/// The owner changes the slot of an open Verifier card's comment (InboxVerdict.slot) before Send. Only the paired phone may; the card is raised again with the new text.
class BotsVerdictEditRequest {
  const BotsVerdictEditRequest({
    this.id,
    this.op = 'bots.verdictEdit',
    required this.itemId,
    required this.text,
  });

  factory BotsVerdictEditRequest.fromJson(JsonMap json) => BotsVerdictEditRequest(
    id: json['id'],
    op: _need(json, 'op', _asString),
    itemId: _need(json, 'itemId', _asString),
    text: _need(json, 'text', _asString),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'op': op,
    'itemId': itemId,
    'text': text,
  };

  final Object? id;
  final String op;

  /// The Inbox item id of the card.
  final String itemId;

  /// The new slot text; the Mac keeps the rest of the comment and refuses text it can't put in.
  final String text;
}

/// The text was saved on the card. An older Mac answers invalid with No such op.
class BotsVerdictEditResponse {
  const BotsVerdictEditResponse({
    this.id,
    this.ok = true,
    required this.data,
  });

  factory BotsVerdictEditResponse.fromJson(JsonMap json) => BotsVerdictEditResponse(
    id: json['id'],
    ok: _need(json, 'ok', _asBool),
    data: _need(json, 'data', (Object? v) => BotsVerdictEditResponseData.fromJson(_asMap(v))),
  );

  JsonMap toJson() => <String, Object?>{
    if (id != null) 'id': id,
    'ok': ok,
    'data': data.toJson(),
  };

  final Object? id;
  final bool ok;

  /// The answer.
  final BotsVerdictEditResponseData data;
}

/// The answer.
class BotsVerdictEditResponseData {
  const BotsVerdictEditResponseData({
    required this.ok,
  });

  factory BotsVerdictEditResponseData.fromJson(JsonMap json) => BotsVerdictEditResponseData(
    ok: _need(json, 'ok', _asBool),
  );

  JsonMap toJson() => <String, Object?>{
    'ok': ok,
  };

  final bool ok;
}

/// Parses a map as the type named by the key and writes it back.
final Map<String, JsonMap Function(JsonMap)> roundtrips = <String, JsonMap Function(JsonMap)>{
  'Subagent': (JsonMap json) => Subagent.fromJson(json).toJson(),
  'PromptQuestion': (JsonMap json) => PromptQuestion.fromJson(json).toJson(),
  'Prompt': (JsonMap json) => Prompt.fromJson(json).toJson(),
  'SessionBot': (JsonMap json) => SessionBot.fromJson(json).toJson(),
  'SessionGate': (JsonMap json) => SessionGate.fromJson(json).toJson(),
  'Takeover': (JsonMap json) => Takeover.fromJson(json).toJson(),
  'SessionNode': (JsonMap json) => SessionNode.fromJson(json).toJson(),
  'LastMessage': (JsonMap json) => LastMessage.fromJson(json).toJson(),
  'Limit': (JsonMap json) => Limit.fromJson(json).toJson(),
  'Facts': (JsonMap json) => Facts.fromJson(json).toJson(),
  'Session': (JsonMap json) => Session.fromJson(json).toJson(),
  'SessionAccount': (JsonMap json) => SessionAccount.fromJson(json).toJson(),
  'Image': (JsonMap json) => Image.fromJson(json).toJson(),
  'ToolStep': (JsonMap json) => ToolStep.fromJson(json).toJson(),
  'ChatMessage': (JsonMap json) => ChatMessage.fromJson(json).toJson(),
  'Command': (JsonMap json) => Command.fromJson(json).toJson(),
  'VizMessage': (JsonMap json) => VizMessage.fromJson(json).toJson(),
  'VizFailure': (JsonMap json) => VizFailure.fromJson(json).toJson(),
  'FlowCall': (JsonMap json) => FlowCall.fromJson(json).toJson(),
  'FlowTurn': (JsonMap json) => FlowTurn.fromJson(json).toJson(),
  'FlowFile': (JsonMap json) => FlowFile.fromJson(json).toJson(),
  'FlowSpec': (JsonMap json) => FlowSpec.fromJson(json).toJson(),
  'DiagramBlock': (JsonMap json) => DiagramBlock.fromJson(json).toJson(),
  'DiagramSpec': (JsonMap json) => DiagramSpec.fromJson(json).toJson(),
  'EntityFile': (JsonMap json) => EntityFile.fromJson(json).toJson(),
  'EntityTable': (JsonMap json) => EntityTable.fromJson(json).toJson(),
  'EntityLink': (JsonMap json) => EntityLink.fromJson(json).toJson(),
  'EntitySpec': (JsonMap json) => EntitySpec.fromJson(json).toJson(),
  'UsagePoint': (JsonMap json) => UsagePoint.fromJson(json).toJson(),
  'UsageTotals': (JsonMap json) => UsageTotals.fromJson(json).toJson(),
  'ChartCount': (JsonMap json) => ChartCount.fromJson(json).toJson(),
  'ModelCount': (JsonMap json) => ModelCount.fromJson(json).toJson(),
  'ChartSpec': (JsonMap json) => ChartSpec.fromJson(json).toJson(),
  'VizSpec': (JsonMap json) => VizSpec.fromJson(json).toJson(),
  'InboxAction': (JsonMap json) => InboxAction.fromJson(json).toJson(),
  'InboxItem': (JsonMap json) => InboxItem.fromJson(json).toJson(),
  'HelloRequest': (JsonMap json) => HelloRequest.fromJson(json).toJson(),
  'PairRequest': (JsonMap json) => PairRequest.fromJson(json).toJson(),
  'PingRequest': (JsonMap json) => PingRequest.fromJson(json).toJson(),
  'SessionsListRequest': (JsonMap json) => SessionsListRequest.fromJson(json).toJson(),
  'ChatGetRequest': (JsonMap json) => ChatGetRequest.fromJson(json).toJson(),
  'VizGetRequest': (JsonMap json) => VizGetRequest.fromJson(json).toJson(),
  'WebSnapshotRequest': (JsonMap json) => WebSnapshotRequest.fromJson(json).toJson(),
  'SessionMessageRequest': (JsonMap json) => SessionMessageRequest.fromJson(json).toJson(),
  'SessionSendNowRequest': (JsonMap json) => SessionSendNowRequest.fromJson(json).toJson(),
  'SessionCommandRequest': (JsonMap json) => SessionCommandRequest.fromJson(json).toJson(),
  'SessionImageBeginRequest': (JsonMap json) => SessionImageBeginRequest.fromJson(json).toJson(),
  'SessionImageChunkRequest': (JsonMap json) => SessionImageChunkRequest.fromJson(json).toJson(),
  'SessionImageEndRequest': (JsonMap json) => SessionImageEndRequest.fromJson(json).toJson(),
  'CommandsListRequest': (JsonMap json) => CommandsListRequest.fromJson(json).toJson(),
  'PromptAnswerRequest': (JsonMap json) => PromptAnswerRequest.fromJson(json).toJson(),
  'SessionNewRequest': (JsonMap json) => SessionNewRequest.fromJson(json).toJson(),
  'ChatImageRequest': (JsonMap json) => ChatImageRequest.fromJson(json).toJson(),
  'SessionTakeoverRequest': (JsonMap json) => SessionTakeoverRequest.fromJson(json).toJson(),
  'ProjectsRecentRequest': (JsonMap json) => ProjectsRecentRequest.fromJson(json).toJson(),
  'SubscribeRequest': (JsonMap json) => SubscribeRequest.fromJson(json).toJson(),
  'UnsubscribeRequest': (JsonMap json) => UnsubscribeRequest.fromJson(json).toJson(),
  'InboxListRequest': (JsonMap json) => InboxListRequest.fromJson(json).toJson(),
  'InboxAnswerRequest': (JsonMap json) => InboxAnswerRequest.fromJson(json).toJson(),
  'HelloResponse': (JsonMap json) => HelloResponse.fromJson(json).toJson(),
  'PairResponse': (JsonMap json) => PairResponse.fromJson(json).toJson(),
  'PingResponse': (JsonMap json) => PingResponse.fromJson(json).toJson(),
  'SessionsListResponse': (JsonMap json) => SessionsListResponse.fromJson(json).toJson(),
  'ChatGetResponse': (JsonMap json) => ChatGetResponse.fromJson(json).toJson(),
  'VizGetResponse': (JsonMap json) => VizGetResponse.fromJson(json).toJson(),
  'WebSnapshotResponse': (JsonMap json) => WebSnapshotResponse.fromJson(json).toJson(),
  'ChatImageResponse': (JsonMap json) => ChatImageResponse.fromJson(json).toJson(),
  'SentResponse': (JsonMap json) => SentResponse.fromJson(json).toJson(),
  'SessionMessageResponse': (JsonMap json) => SessionMessageResponse.fromJson(json).toJson(),
  'SessionSendNowResponse': (JsonMap json) => SessionSendNowResponse.fromJson(json).toJson(),
  'SessionCommandResponse': (JsonMap json) => SessionCommandResponse.fromJson(json).toJson(),
  'SessionImageEndResponse': (JsonMap json) => SessionImageEndResponse.fromJson(json).toJson(),
  'SessionImageBeginResponse': (JsonMap json) => SessionImageBeginResponse.fromJson(json).toJson(),
  'SessionImageChunkResponse': (JsonMap json) => SessionImageChunkResponse.fromJson(json).toJson(),
  'CommandsListResponse': (JsonMap json) => CommandsListResponse.fromJson(json).toJson(),
  'PromptAnswerResponse': (JsonMap json) => PromptAnswerResponse.fromJson(json).toJson(),
  'SessionNewResponse': (JsonMap json) => SessionNewResponse.fromJson(json).toJson(),
  'SessionTakeoverResponse': (JsonMap json) => SessionTakeoverResponse.fromJson(json).toJson(),
  'ProjectsRecentResponse': (JsonMap json) => ProjectsRecentResponse.fromJson(json).toJson(),
  'SubscribeResponse': (JsonMap json) => SubscribeResponse.fromJson(json).toJson(),
  'UnsubscribeResponse': (JsonMap json) => UnsubscribeResponse.fromJson(json).toJson(),
  'InboxListResponse': (JsonMap json) => InboxListResponse.fromJson(json).toJson(),
  'InboxAnswerResponse': (JsonMap json) => InboxAnswerResponse.fromJson(json).toJson(),
  'ErrorResponse': (JsonMap json) => ErrorResponse.fromJson(json).toJson(),
  'SessionsEvent': (JsonMap json) => SessionsEvent.fromJson(json).toJson(),
  'PromptEvent': (JsonMap json) => PromptEvent.fromJson(json).toJson(),
  'PromptResolvedEvent': (JsonMap json) => PromptResolvedEvent.fromJson(json).toJson(),
  'ChatEvent': (JsonMap json) => ChatEvent.fromJson(json).toJson(),
  'OpenEvent': (JsonMap json) => OpenEvent.fromJson(json).toJson(),
  'InboxEvent': (JsonMap json) => InboxEvent.fromJson(json).toJson(),
  'InboxRemovedEvent': (JsonMap json) => InboxRemovedEvent.fromJson(json).toJson(),
  'ClusterNode': (JsonMap json) => ClusterNode.fromJson(json).toJson(),
  'HelloCluster': (JsonMap json) => HelloCluster.fromJson(json).toJson(),
  'HeldRef': (JsonMap json) => HeldRef.fromJson(json).toJson(),
  'HeldEntry': (JsonMap json) => HeldEntry.fromJson(json).toJson(),
  'HeldNotice': (JsonMap json) => HeldNotice.fromJson(json).toJson(),
  'HeldListRequest': (JsonMap json) => HeldListRequest.fromJson(json).toJson(),
  'HeldCancelRequest': (JsonMap json) => HeldCancelRequest.fromJson(json).toJson(),
  'HeldConfirmRequest': (JsonMap json) => HeldConfirmRequest.fromJson(json).toJson(),
  'HeldResponse': (JsonMap json) => HeldResponse.fromJson(json).toJson(),
  'HeldListResponse': (JsonMap json) => HeldListResponse.fromJson(json).toJson(),
  'HeldCancelResponse': (JsonMap json) => HeldCancelResponse.fromJson(json).toJson(),
  'HeldConfirmResponse': (JsonMap json) => HeldConfirmResponse.fromJson(json).toJson(),
  'HeldChangedEvent': (JsonMap json) => HeldChangedEvent.fromJson(json).toJson(),
  'ClusterMachine': (JsonMap json) => ClusterMachine.fromJson(json).toJson(),
  'ClusterMachinesRequest': (JsonMap json) => ClusterMachinesRequest.fromJson(json).toJson(),
  'ClusterPromoteRequest': (JsonMap json) => ClusterPromoteRequest.fromJson(json).toJson(),
  'ClusterMachinesResponse': (JsonMap json) => ClusterMachinesResponse.fromJson(json).toJson(),
  'ClusterPromoteResponse': (JsonMap json) => ClusterPromoteResponse.fromJson(json).toJson(),
  'WorkItem': (JsonMap json) => WorkItem.fromJson(json).toJson(),
  'WorkTask': (JsonMap json) => WorkTask.fromJson(json).toJson(),
  'WorkLogLine': (JsonMap json) => WorkLogLine.fromJson(json).toJson(),
  'WorkNote': (JsonMap json) => WorkNote.fromJson(json).toJson(),
  'WorkOutput': (JsonMap json) => WorkOutput.fromJson(json).toJson(),
  'WorkBots': (JsonMap json) => WorkBots.fromJson(json).toJson(),
  'WorkListRequest': (JsonMap json) => WorkListRequest.fromJson(json).toJson(),
  'WorkGetRequest': (JsonMap json) => WorkGetRequest.fromJson(json).toJson(),
  'WorkSteerRequest': (JsonMap json) => WorkSteerRequest.fromJson(json).toJson(),
  'WorkDecideRequest': (JsonMap json) => WorkDecideRequest.fromJson(json).toJson(),
  'WorkStopRequest': (JsonMap json) => WorkStopRequest.fromJson(json).toJson(),
  'WorkOutputsRequest': (JsonMap json) => WorkOutputsRequest.fromJson(json).toJson(),
  'OutputGetRequest': (JsonMap json) => OutputGetRequest.fromJson(json).toJson(),
  'WorkListResponse': (JsonMap json) => WorkListResponse.fromJson(json).toJson(),
  'WorkGetResponse': (JsonMap json) => WorkGetResponse.fromJson(json).toJson(),
  'WorkSteerResponse': (JsonMap json) => WorkSteerResponse.fromJson(json).toJson(),
  'WorkDecideResponse': (JsonMap json) => WorkDecideResponse.fromJson(json).toJson(),
  'WorkStopResponse': (JsonMap json) => WorkStopResponse.fromJson(json).toJson(),
  'WorkOutputsResponse': (JsonMap json) => WorkOutputsResponse.fromJson(json).toJson(),
  'OutputGetResponse': (JsonMap json) => OutputGetResponse.fromJson(json).toJson(),
  'WorkProofRequest': (JsonMap json) => WorkProofRequest.fromJson(json).toJson(),
  'WorkProofResponse': (JsonMap json) => WorkProofResponse.fromJson(json).toJson(),
  'WorkPr': (JsonMap json) => WorkPr.fromJson(json).toJson(),
  'WorkCheckCounts': (JsonMap json) => WorkCheckCounts.fromJson(json).toJson(),
  'WorkProgress': (JsonMap json) => WorkProgress.fromJson(json).toJson(),
  'WorkProof': (JsonMap json) => WorkProof.fromJson(json).toJson(),
  'InboxGrant': (JsonMap json) => InboxGrant.fromJson(json).toJson(),
  'InboxVerdict': (JsonMap json) => InboxVerdict.fromJson(json).toJson(),
  'BotsStopAllRequest': (JsonMap json) => BotsStopAllRequest.fromJson(json).toJson(),
  'BotsStopAllResponse': (JsonMap json) => BotsStopAllResponse.fromJson(json).toJson(),
  'BotMemoryEntry': (JsonMap json) => BotMemoryEntry.fromJson(json).toJson(),
  'BotEpisode': (JsonMap json) => BotEpisode.fromJson(json).toJson(),
  'BotsMemoryRequest': (JsonMap json) => BotsMemoryRequest.fromJson(json).toJson(),
  'BotsMemoryResponse': (JsonMap json) => BotsMemoryResponse.fromJson(json).toJson(),
  'BotJournalStep': (JsonMap json) => BotJournalStep.fromJson(json).toJson(),
  'BotsJournalRequest': (JsonMap json) => BotsJournalRequest.fromJson(json).toJson(),
  'BotsJournalResponse': (JsonMap json) => BotsJournalResponse.fromJson(json).toJson(),
  'BotSecretRule': (JsonMap json) => BotSecretRule.fromJson(json).toJson(),
  'BotsSecretsRequest': (JsonMap json) => BotsSecretsRequest.fromJson(json).toJson(),
  'BotsSecretsResponse': (JsonMap json) => BotsSecretsResponse.fromJson(json).toJson(),
  'BotsSecretsRevokeRequest': (JsonMap json) => BotsSecretsRevokeRequest.fromJson(json).toJson(),
  'BotsSecretsRevokeResponse': (JsonMap json) => BotsSecretsRevokeResponse.fromJson(json).toJson(),
  'MediaRef': (JsonMap json) => MediaRef.fromJson(json).toJson(),
  'MediaListRequest': (JsonMap json) => MediaListRequest.fromJson(json).toJson(),
  'MediaListResponse': (JsonMap json) => MediaListResponse.fromJson(json).toJson(),
  'MediaThumbRequest': (JsonMap json) => MediaThumbRequest.fromJson(json).toJson(),
  'MediaThumbResponse': (JsonMap json) => MediaThumbResponse.fromJson(json).toJson(),
  'MediaGetRequest': (JsonMap json) => MediaGetRequest.fromJson(json).toJson(),
  'MediaGetResponse': (JsonMap json) => MediaGetResponse.fromJson(json).toJson(),
  'BotActionPayload': (JsonMap json) => BotActionPayload.fromJson(json).toJson(),
  'BotActionVerdict': (JsonMap json) => BotActionVerdict.fromJson(json).toJson(),
  'BotActionCard': (JsonMap json) => BotActionCard.fromJson(json).toJson(),
  'BotsActionsRequest': (JsonMap json) => BotsActionsRequest.fromJson(json).toJson(),
  'BotsActionsResponse': (JsonMap json) => BotsActionsResponse.fromJson(json).toJson(),
  'BotsActionDecideRequest': (JsonMap json) => BotsActionDecideRequest.fromJson(json).toJson(),
  'BotsActionDecideResponse': (JsonMap json) => BotsActionDecideResponse.fromJson(json).toJson(),
  'BotsVerdictEditRequest': (JsonMap json) => BotsVerdictEditRequest.fromJson(json).toJson(),
  'BotsVerdictEditResponse': (JsonMap json) => BotsVerdictEditResponse.fromJson(json).toJson(),
};
