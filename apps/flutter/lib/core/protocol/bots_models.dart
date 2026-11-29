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
  });

  factory BotItem.fromJson(Json json) {
    final Json links = json['links'] is Map<Object?, Object?>
        ? json.object('links')
        : const <String, Object?>{};
    final Json tasks = json['tasks'] is Map<Object?, Object?>
        ? json.object('tasks')
        : const <String, Object?>{};
    return BotItem(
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
