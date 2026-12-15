import 'json.dart';

class BotsInfo {
  const BotsInfo({this.enabled = true, this.waiting});

  factory BotsInfo.fromJson(Object? raw) {
    if (raw is! Map<Object?, Object?>) return const BotsInfo();
    final Json json = raw.cast<String, Object?>();
    return BotsInfo(
      enabled: json.boolean('enabled', orElse: true),
      waiting: json['waiting'] is num
          ? json.integer('waiting', orElse: 0)
          : null,
    );
  }

  final bool enabled;
  final int? waiting;
}

enum BotAction {
  approve,
  reject,
  park,
  retry,
  stop;

  bool get isDecision => this != BotAction.stop;
}

const List<String> botGroups = <String>[
  'waiting_for_you',
  'blocked',
  'review',
  'building',
  'planning',
  'queued',
  'parked',
  'proposed',
  'done',
  'closed',
];

String botGroupOfState(String? state) {
  final String head = (state ?? '').split(':').first;
  if (head == 'stuck') return 'blocked';
  return botGroups.contains(head) ? head : 'queued';
}

String? _linkText(Object? value) {
  if (value is String && value.isNotEmpty) return value;
  if (value is num) return '${value.toInt()}';
  return null;
}

int? _intOrNull(Json json, String key) =>
    json[key] is num ? json.integer(key, orElse: 0) : null;

List<T> parseBotList<T>(Object? raw, T Function(Json json) read) {
  if (raw is! List<Object?>) return <T>[];
  final List<T> found = <T>[];
  for (final Object? entry in raw) {
    if (entry is! Map<Object?, Object?>) continue;
    try {
      found.add(read(entry.cast<String, Object?>()));
    } on FormatException {
      continue;
    }
  }
  return found;
}

class BotPr {
  const BotPr({required this.number, required this.url, this.draft = true});

  static BotPr? read(Object? raw) {
    if (raw is! Map<Object?, Object?>) return null;
    final Json json = raw.cast<String, Object?>();
    final String? url = json.strOrNull('url');
    if (json['number'] is! num || url == null) return null;
    if (!url.startsWith(botPrHost)) return null;
    return BotPr(
      number: json.integer('number', orElse: 0),
      url: url,
      draft: json.boolean('draft', orElse: true),
    );
  }

  final int number;
  final String url;
  final bool draft;
}

const String botPrHost = 'https://github.com/';

class BotChecks {
  const BotChecks({this.passed = 0, this.failed = 0, this.running = 0});

  static BotChecks? read(Object? raw) {
    if (raw is! Map<Object?, Object?>) return null;
    final Json json = raw.cast<String, Object?>();
    return BotChecks(
      passed: json.integer('passed', orElse: 0),
      failed: json.integer('failed', orElse: 0),
      running: json.integer('running', orElse: 0),
    );
  }

  final int passed;
  final int failed;
  final int running;

  bool get any => passed + failed + running > 0;
}

class BotProgress {
  const BotProgress({
    this.detail,
    this.writerRuns = 0,
    this.stepUps = 0,
    this.fixRounds = 0,
    this.reviewRounds = 0,
    this.ciRounds = 0,
    this.checkMs = 0,
    this.head,
    this.pr,
    this.checks,
    this.parkedUntil,
    this.weekShare,
  });

  static BotProgress? read(Object? raw) {
    if (raw is! Map<Object?, Object?>) return null;
    final Json json = raw.cast<String, Object?>();
    return BotProgress(
      detail: json.strOrNull('detail'),
      writerRuns: json.integer('writerRuns', orElse: 0),
      stepUps: json.integer('stepUps', orElse: 0),
      fixRounds: json.integer('fixRounds', orElse: 0),
      reviewRounds: json.integer('reviewRounds', orElse: 0),
      ciRounds: json.integer('ciRounds', orElse: 0),
      checkMs: json.integer('checkMs', orElse: 0),
      head: json.strOrNull('head'),
      pr: BotPr.read(json['pr']),
      checks: BotChecks.read(json['checks']),
      parkedUntil: _intOrNull(json, 'parkedUntil'),
      weekShare: json['weekShare'] is num
          ? (json['weekShare'] as num).toDouble()
          : null,
    );
  }

  final String? detail;
  final int writerRuns;
  final int stepUps;
  final int fixRounds;
  final int reviewRounds;
  final int ciRounds;
  final int checkMs;
  final String? head;
  final BotPr? pr;
  final BotChecks? checks;
  final int? parkedUntil;
  final double? weekShare;
}

class BotChild {
  const BotChild({required this.id, this.shown});

  factory BotChild.fromJson(Json json) =>
      BotChild(id: json.str('id'), shown: json.strOrNull('shown'));

  final String id;
  final String? shown;
}

class BotItem {
  const BotItem({
    required this.id,
    this.project,
    this.title,
    this.state,
    this.shown,
    this.detail,
    this.owner,
    this.priority,
    this.kind,
    this.held = false,
    this.untilMs,
    this.issue,
    this.pr,
    this.children = const <BotChild>[],
    this.updatedMs,
    this.since,
    this.tasksDone,
    this.tasksTotal,
    this.progress,
    this.pullRequest,
    this.checks,
    this.proofReady = false,
  });

  factory BotItem.fromJson(Json json) {
    final Json links = json['links'] is Map<Object?, Object?>
        ? json.object('links')
        : const <String, Object?>{};
    final Json tasks = json['tasks'] is Map<Object?, Object?>
        ? json.object('tasks')
        : const <String, Object?>{};
    final BotProgress? progress = BotProgress.read(json['progress']);
    return BotItem(
      progress: progress,
      pullRequest: BotPr.read(json['pr']) ?? progress?.pr,
      checks: BotChecks.read(json['checks']) ?? progress?.checks,
      proofReady: json.boolean('proofReady'),
      id: json.str('id'),
      project: json.strOrNull('project'),
      title: json.strOrNull('title'),
      state: json.strOrNull('state'),
      shown: json.strOrNull('shown'),
      detail: json.strOrNull('detail'),
      owner: json.strOrNull('owner'),
      priority: json.strOrNull('priority'),
      kind: json.strOrNull('kind'),
      held: json.boolean('held'),
      untilMs: _intOrNull(json, 'untilMs'),
      issue: _linkText(links['issue']),
      pr: _linkText(links['pr']),
      children: parseBotList(json['children'], BotChild.fromJson),
      updatedMs: _intOrNull(json, 'updatedMs'),
      since: _intOrNull(json, 'since'),
      tasksDone: _intOrNull(tasks, 'done'),
      tasksTotal: _intOrNull(tasks, 'total'),
    );
  }

  final String id;
  final String? project;
  final String? title;
  final String? state;
  final String? shown;
  final String? detail;
  final String? owner;
  final String? priority;
  final String? kind;
  final bool held;
  final int? untilMs;
  final String? issue;
  final String? pr;
  final List<BotChild> children;
  final int? updatedMs;
  final int? since;
  final int? tasksDone;
  final int? tasksTotal;
  final BotProgress? progress;
  final BotPr? pullRequest;
  final BotChecks? checks;
  final bool proofReady;

  String get group => (shown != null && botGroups.contains(shown))
      ? shown!
      : botGroupOfState(state);
  String get label => (title != null && title!.isNotEmpty) ? title! : id;
  bool get planWaiting => state == 'waiting_for_you:plan';

  List<BotAction> get actions => switch (group) {
    'proposed' => const <BotAction>[BotAction.approve, BotAction.reject],
    'waiting_for_you' when planWaiting => const <BotAction>[BotAction.reject],
    'waiting_for_you' => const <BotAction>[BotAction.park, BotAction.reject],
    'blocked' => const <BotAction>[
      BotAction.retry,
      BotAction.park,
      BotAction.reject,
    ],
    'parked' => const <BotAction>[BotAction.retry, BotAction.reject],
    'queued' => const <BotAction>[BotAction.park, BotAction.reject],
    'review' ||
    'building' ||
    'planning' when held => const <BotAction>[BotAction.retry, BotAction.park],
    'review' ||
    'building' ||
    'planning' => const <BotAction>[BotAction.stop, BotAction.park],
    _ => const <BotAction>[],
  };
}

class BotTask {
  const BotTask({required this.n, this.title, this.status});

  factory BotTask.fromJson(Json json) => BotTask(
    n: json.integer('n', orElse: 0),
    title: json.strOrNull('title'),
    status: json.strOrNull('status'),
  );

  final int n;
  final String? title;
  final String? status;
}

class BotLogLine {
  const BotLogLine({
    required this.n,
    this.atMs,
    this.kind,
    this.by,
    this.from,
    this.to,
    this.count,
  });

  factory BotLogLine.fromJson(Json json) => BotLogLine(
    n: json.integer('n', orElse: 0),
    atMs: _intOrNull(json, 'atMs'),
    kind: json.strOrNull('kind'),
    by: json.strOrNull('by'),
    from: json.strOrNull('from'),
    to: json.strOrNull('to'),
    count: _intOrNull(json, 'count'),
  );

  final int n;
  final int? atMs;
  final String? kind;
  final String? by;
  final String? from;
  final String? to;
  final int? count;
}

class BotNote {
  const BotNote({
    required this.n,
    this.kind,
    this.by,
    this.atMs,
    this.forBot,
    this.text,
  });

  factory BotNote.fromJson(Json json) => BotNote(
    n: json.integer('n', orElse: 0),
    kind: json.strOrNull('kind'),
    by: json.strOrNull('by'),
    atMs: _intOrNull(json, 'atMs'),
    forBot: json.strOrNull('forBot'),
    text: json.strOrNull('text'),
  );

  final int n;
  final String? kind;
  final String? by;
  final int? atMs;
  final String? forBot;
  final String? text;
}

class BotOutput {
  const BotOutput({
    required this.id,
    this.kind,
    this.mime,
    this.size,
    this.bot,
    this.createdMs,
    this.trust,
  });

  factory BotOutput.fromJson(Json json) => BotOutput(
    id: json.str('id'),
    kind: json.strOrNull('kind'),
    mime: json.strOrNull('mime'),
    size: _intOrNull(json, 'size'),
    bot: json.strOrNull('bot'),
    createdMs: _intOrNull(json, 'createdMs'),
    trust: json.strOrNull('trust'),
  );

  final String id;
  final String? kind;
  final String? mime;
  final int? size;
  final String? bot;
  final int? createdMs;
  final String? trust;
}

class BotRoom {
  const BotRoom({
    required this.item,
    this.tasks = const <BotTask>[],
    this.events = const <BotLogLine>[],
    this.notes = const <BotNote>[],
    this.hasMore = false,
  });

  factory BotRoom.fromJson(Json json) => BotRoom(
    item: BotItem.fromJson(json.object('item')),
    tasks: parseBotList(json['tasks'], BotTask.fromJson),
    events: parseBotList(json['events'], BotLogLine.fromJson),
    notes: parseBotList(json['notes'], BotNote.fromJson),
    hasMore: json.boolean('hasMore'),
  );

  final BotItem item;
  final List<BotTask> tasks;
  final List<BotLogLine> events;
  final List<BotNote> notes;
  final bool hasMore;
}

class BotProofCheck {
  const BotProofCheck({this.kind, this.node, this.result, this.ms = 0});

  factory BotProofCheck.fromJson(Json json) => BotProofCheck(
    kind: json.strOrNull('kind'),
    node: json.strOrNull('node'),
    result: json.strOrNull('result'),
    ms: json.integer('ms', orElse: 0),
  );

  final String? kind;
  final String? node;
  final String? result;
  final int ms;
}

class BotProofCommit {
  const BotProofCommit({required this.sha, this.role});

  factory BotProofCommit.fromJson(Json json) =>
      BotProofCommit(sha: json.str('sha'), role: json.strOrNull('role'));

  final String sha;
  final String? role;
}

class BotProof {
  const BotProof({
    this.spec,
    this.head,
    this.commits = const <BotProofCommit>[],
    this.reproMain,
    this.reproBranch,
    this.checks = const <BotProofCheck>[],
    this.zoneResult,
    this.protectedFiles = const <String>[],
    this.files,
    this.lines,
    this.reviewModel,
    this.reviewVerdict,
    this.reviewRounds,
    this.must,
    this.should,
    this.writerTool,
    this.writerModel,
    this.writerEffort,
    this.units,
    this.tokens,
  });

  factory BotProof.fromJson(Json json) {
    Json part(String key) => json[key] is Map<Object?, Object?>
        ? json.object(key)
        : const <String, Object?>{};
    final Json repro = part('repro');
    final Json zone = part('zone');
    final Json scope = part('scope');
    final Json review = part('review');
    final Json findings = review['findings'] is Map<Object?, Object?>
        ? review.object('findings')
        : const <String, Object?>{};
    final Json writer = part('writer');
    final Json cost = part('cost');
    final Json spec = part('spec');
    final Json main = repro['main'] is Map<Object?, Object?>
        ? repro.object('main')
        : const <String, Object?>{};
    final Json branch = repro['branch'] is Map<Object?, Object?>
        ? repro.object('branch')
        : const <String, Object?>{};
    return BotProof(
      spec: spec.strOrNull('sha256'),
      head: json.strOrNull('head'),
      commits: parseBotList(json['commits'], BotProofCommit.fromJson),
      reproMain: main.strOrNull('result'),
      reproBranch: branch.strOrNull('result'),
      checks: parseBotList(json['checks'], BotProofCheck.fromJson),
      zoneResult: zone.strOrNull('result'),
      protectedFiles: zone['protected'] is List<Object?>
          ? (zone['protected'] as List<Object?>).whereType<String>().toList()
          : const <String>[],
      files: _intOrNull(scope, 'files'),
      lines: _intOrNull(scope, 'lines'),
      reviewModel: review.strOrNull('model'),
      reviewVerdict: review.strOrNull('verdict'),
      reviewRounds: _intOrNull(review, 'rounds'),
      must: _intOrNull(findings, 'must'),
      should: _intOrNull(findings, 'should'),
      writerTool: writer.strOrNull('tool'),
      writerModel: writer.strOrNull('model'),
      writerEffort: writer.strOrNull('effort'),
      units: cost['units'] is num ? (cost['units'] as num).toDouble() : null,
      tokens: _intOrNull(cost, 'tokens'),
    );
  }

  final String? spec;
  final String? head;
  final List<BotProofCommit> commits;
  final String? reproMain;
  final String? reproBranch;
  final List<BotProofCheck> checks;
  final String? zoneResult;
  final List<String> protectedFiles;
  final int? files;
  final int? lines;
  final String? reviewModel;
  final String? reviewVerdict;
  final int? reviewRounds;
  final int? must;
  final int? should;
  final String? writerTool;
  final String? writerModel;
  final String? writerEffort;
  final double? units;
  final int? tokens;
}

class GrantCard {
  const GrantCard({
    this.bot,
    this.project,
    this.tools = const <String>[],
    this.paths = const <String>[],
    this.commands = const <String>[],
    this.network = false,
    this.publish = const <String>[],
    this.checks = false,
    this.writer,
    this.stepUp,
    this.expiresAt,
  });

  static GrantCard? read(Object? raw) {
    if (raw is! Map<Object?, Object?>) return null;
    final Json json = raw.cast<String, Object?>();
    List<String> names(String key) => json[key] is List<Object?>
        ? (json[key] as List<Object?>).whereType<String>().toList()
        : const <String>[];
    GrantModel? model(String key) {
      final Object? value = json[key];
      if (value is! Map<Object?, Object?>) return null;
      final Json map = value.cast<String, Object?>();
      final String? tool = map.strOrNull('tool');
      final String? name = map.strOrNull('model');
      final String? effort = map.strOrNull('effort');
      if (tool == null || name == null || effort == null) return null;
      return GrantModel(tool: tool, model: name, effort: effort);
    }

    final int? ends = _intOrNull(json, 'expiresAt');
    return GrantCard(
      bot: json.strOrNull('bot'),
      project: json.strOrNull('project'),
      tools: names('tools'),
      paths: names('paths'),
      commands: names('commands'),
      network: json.boolean('network'),
      publish: names('publish'),
      checks: json.boolean('checks'),
      writer: model('writer'),
      stepUp: model('stepUp'),
      expiresAt: (ends != null && ends > 0) ? ends : null,
    );
  }

  final String? bot;
  final String? project;
  final List<String> tools;
  final List<String> paths;
  final List<String> commands;
  final bool network;
  final List<String> publish;
  final bool checks;
  final GrantModel? writer;
  final GrantModel? stepUp;
  final int? expiresAt;
}

class GrantModel {
  const GrantModel({
    required this.tool,
    required this.model,
    required this.effort,
  });

  final String tool;
  final String model;
  final String effort;
}

class VerdictCard {
  const VerdictCard({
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
    this.closes = false,
    this.editable = false,
  });

  static VerdictCard? read(Object? raw) {
    if (raw is! Map<Object?, Object?>) return null;
    final Json json = raw.cast<String, Object?>();
    return VerdictCard(
      repo: json.strOrNull('repo'),
      number: _intOrNull(json, 'number'),
      url: json.strOrNull('url'),
      outcome: json.strOrNull('outcome'),
      trust: json.strOrNull('trust'),
      confidence: json.strOrNull('confidence'),
      comment: json.strOrNull('comment'),
      slot: json.strOrNull('slot'),
      status: json.strOrNull('status'),
      label: json.strOrNull('label'),
      closes: json['closes'] == true,
      editable: json['editable'] == true,
    );
  }

  final String? repo;
  final int? number;
  final String? url;
  final String? outcome;
  final String? trust;
  final String? confidence;
  final String? comment;
  final String? slot;
  final String? status;
  final String? label;
  final bool closes;
  final bool editable;

  bool get canEdit => editable && (slot ?? '').trim().isNotEmpty;
}
