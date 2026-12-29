import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../app/l10n_holder.dart';
import '../../core/net/bridge_client.dart';
import '../../l10n/app_localizations.dart';
import '../connection/connection.dart';
import '../sessions/sessions_notifier.dart';

class SlashCommand {
  const SlashCommand({
    required this.name,
    required this.description,
    this.argumentHint,
    this.route,
    this.routeWithValue,
    this.source,
    this.available,
  });
  final String name;
  final String description;
  final String? argumentHint;
  final String? route;
  final String? routeWithValue;
  final String? source;
  final bool? available;
}

class SlashCatalog {
  const SlashCatalog({
    this.commands = const <SlashCommand>[],
    this.reason,
    this.complete,
  });
  final List<SlashCommand> commands;
  final String? reason;
  final bool? complete;

  bool get hasRoutes => commands.any((SlashCommand c) => c.route != null);
}

enum SlashHoldKind {
  unavailable,
  terminal,
  macApp,
  compactUnsupported,
  optionOnMac,
  unknown,
}

class SlashHold {
  const SlashHold(this.kind, this.command);
  final SlashHoldKind kind;
  final String command;
}

List<SlashCommand> builtInSlashCommandsFor(AppL10n l10n) => <SlashCommand>[
  SlashCommand(name: 'clear', description: l10n.chatSlashClear),
  SlashCommand(name: 'compact', description: l10n.chatSlashCompact),
  SlashCommand(name: 'context', description: l10n.chatSlashContext),
  SlashCommand(name: 'cost', description: l10n.chatSlashCost),
  SlashCommand(name: 'usage', description: l10n.chatSlashUsage),
  SlashCommand(name: 'model', description: l10n.chatSlashModel),
  SlashCommand(name: 'effort', description: l10n.chatSlashEffort),
  SlashCommand(name: 'review', description: l10n.chatSlashReview),
  SlashCommand(name: 'security-review', description: l10n.chatSlashSecurityReview),
  SlashCommand(name: 'init', description: l10n.chatSlashInit),
  SlashCommand(name: 'memory', description: l10n.chatSlashMemory),
  SlashCommand(name: 'rewind', description: l10n.chatSlashRewind),
  SlashCommand(name: 'rename', description: l10n.chatSlashRename),
  SlashCommand(name: 'status', description: l10n.chatSlashStatus),
  SlashCommand(name: 'todos', description: l10n.chatSlashTodos),
  SlashCommand(name: 'help', description: l10n.chatSlashHelp),
];

final List<SlashCommand> builtInSlashCommands = builtInSlashCommandsFor(L10nHolder.current);

final slashCatalogProvider = NotifierProvider.family<SlashCatalogNotifier, SlashCatalog, String>(SlashCatalogNotifier.new);

final slashCommandsProvider = Provider.family<List<SlashCommand>, String>(
  (Ref ref, String sessionId) => ref.watch(slashCatalogProvider(sessionId).select((SlashCatalog c) => c.commands)),
);

class SlashCatalogNotifier extends Notifier<SlashCatalog> {
  SlashCatalogNotifier(this.sessionId);
  final String sessionId;

  static const Duration minRefreshInterval = Duration(seconds: 5);
  static const Duration holdRefreshTimeout = Duration(seconds: 3);

  int _requestSeq = 0;
  Future<void>? _inFlight;
  DateTime? _lastAsked;
  BridgeClient? _loadedClient;
  bool _answered = false;

  static SlashCatalog _starting(String? tool) =>
      SlashCatalog(commands: (tool ?? 'claude') == 'claude' ? builtInSlashCommands : const <SlashCommand>[]);

  String? _tool(SessionsState sessions) => sessions.byId(sessionId)?.tool;

  @override
  SlashCatalog build() {
    final BridgeClient? client = ref.watch(bridgeClientProvider);
    ref.watch(connectedCountProvider);
    _requestSeq++;
    _inFlight = null;
    _lastAsked = null;
    _loadedClient = client;
    _answered = false;
    ref.listen<String?>(sessionsProvider.select(_tool), (String? _, String? tool) {
      if (_answered) return;
      state = SlashCatalog(commands: _starting(tool).commands, reason: state.reason, complete: state.complete);
    });
    if (client != null && client.isConnected) {
      unawaited(_startRefresh(client, force: true));
    }
    return _starting(_tool(ref.read(sessionsProvider)));
  }

  Future<void> refresh({bool force = false}) {
    final BridgeClient? client = ref.read(bridgeClientProvider);
    if (client == null || !client.isConnected) return Future<void>.value();
    return _startRefresh(client, force: force);
  }

  Future<void> refreshForHold({Duration timeout = holdRefreshTimeout}) async {
    try {
      await refresh(force: true).timeout(timeout);
    } on TimeoutException {
      return;
    }
  }

  Future<void> _startRefresh(BridgeClient client, {required bool force}) async {
    if (_inFlight != null) {
      if (force) await _inFlight;
      return;
    }
    final DateTime now = DateTime.now();
    if (!force && _lastAsked != null && now.difference(_lastAsked!) < minRefreshInterval) {
      return;
    }
    final int seq = ++_requestSeq;
    final String targetSession = sessionId;
    _lastAsked = now;
    _loadedClient = client;
    final Future<void> run = _load(client, targetSession, seq);
    _inFlight = run;
    try {
      await run;
    } finally {
      if (_requestSeq == seq) _inFlight = null;
    }
  }

  Future<void> _load(BridgeClient client, String targetSession, int seq) async {
    try {
      final result = await client.commandsListFull(targetSession);
      if (!ref.mounted || targetSession != sessionId || seq != _requestSeq || !identical(client, _loadedClient)) {
        return;
      }
      if (result.commands.isEmpty) {
        if (result.reason != null) {
          state = SlashCatalog(commands: state.commands, reason: result.reason, complete: result.complete);
        }
        return;
      }
      _answered = true;
      state = SlashCatalog(
        commands: <SlashCommand>[
          for (final r in result.commands)
            SlashCommand(
              name: r.name,
              description: r.description,
              argumentHint: r.argumentHint,
              route: r.route,
              routeWithValue: r.routeWithValue,
              source: r.source,
              available: r.available,
            ),
        ],
        reason: result.reason,
        complete: result.complete,
      );
    } on BridgeException catch (error) {
      debugPrint('SlashCatalogNotifier($targetSession): ${error.code} ${error.message}');
    }
  }
}

final RegExp _commandWordPattern = RegExp(r'^[A-Za-z0-9_:.-]+$');

(String name, String rest)? parseSlashCommand(String text) {
  final String trimmed = text.trimLeft();
  if (!trimmed.startsWith('/')) return null;
  final String after = trimmed.substring(1).trimLeft();
  if (after.isEmpty) return null;
  final int gap = after.indexOf(RegExp(r'\s'));
  if (gap < 0) return (after, '');
  return (after.substring(0, gap), after.substring(gap).trim());
}

String? slashCommandWord(String text) {
  final (String name, String _)? parsed = parseSlashCommand(text);
  if (parsed == null) return null;
  return _commandWordPattern.hasMatch(parsed.$1) ? parsed.$1 : null;
}

SlashCommand? _findCommand(List<SlashCommand> commands, String lower) {
  for (final SlashCommand c in commands) {
    if (c.name.toLowerCase() == lower) return c;
  }
  for (final SlashCommand c in commands) {
    if (c.name.toLowerCase().split(':').last == lower) return c;
  }
  return null;
}

bool canSendCompact(String text, SlashCatalog catalog) {
  final (String name, String rest)? parsed = parseSlashCommand(text);
  if (parsed == null) return false;
  final String? word = slashCommandWord(text);
  if (word == null) return false;
  final SlashCommand? matched = _findCommand(catalog.commands, word.toLowerCase());
  if (matched == null || matched.available != true) return false;
  final String? effective = parsed.$2.isNotEmpty && matched.routeWithValue != null ? matched.routeWithValue : matched.route;
  return effective == 'compact';
}

SlashHold? slashHoldForCommand(SlashCommand command) {
  if (command.available == false) {
    return SlashHold(SlashHoldKind.unavailable, '/${command.name}');
  }
  return _holdForRoute(command.route, '/${command.name}');
}

SlashHold? slashHoldFor(String text, SlashCatalog catalog) {
  final (String name, String rest)? parsed = parseSlashCommand(text);
  if (parsed == null) return null;
  final String? word = slashCommandWord(text);
  if (word == null) return null;
  if (catalog.commands.isEmpty || !catalog.hasRoutes) return null;
  final String lower = word.toLowerCase();
  final SlashCommand? matched = _findCommand(catalog.commands, lower);
  if (matched == null) {
    if (lower.startsWith('mcp__')) return null;
    return catalog.complete == true ? SlashHold(SlashHoldKind.unknown, '/$word') : null;
  }
  if (matched.available == false) {
    return SlashHold(SlashHoldKind.unavailable, '/${matched.name}');
  }
  final String? effective = parsed.$2.isNotEmpty && matched.routeWithValue != null ? matched.routeWithValue : matched.route;
  return _holdForRoute(effective, '/${matched.name}');
}

SlashHold? _holdForRoute(String? route, String command) => switch (route) {
  'terminal' => SlashHold(SlashHoldKind.terminal, command),
  'app' => SlashHold(SlashHoldKind.macApp, command),
  'compact' => SlashHold(SlashHoldKind.compactUnsupported, command),
  'option' => SlashHold(SlashHoldKind.optionOnMac, command),
  _ => null,
};

String slashHoldText(AppL10n l10n, SlashHold hold) => switch (hold.kind) {
  SlashHoldKind.unavailable => l10n.chatSlashHeldUnavailable(hold.command),
  SlashHoldKind.terminal => l10n.chatSlashHeldTerminal(hold.command),
  SlashHoldKind.macApp => l10n.chatSlashHeldMac(hold.command),
  SlashHoldKind.compactUnsupported => l10n.chatSlashHeldCompact(hold.command),
  SlashHoldKind.optionOnMac => l10n.chatSlashHeldOption(hold.command),
  SlashHoldKind.unknown => l10n.chatSlashHeldUnknown(hold.command),
};

String? slashReasonText(AppL10n l10n, String? reason) => switch (reason) {
  'not_loaded' => l10n.chatSlashListNotLoaded,
  'not_here' || 'not_yet' => l10n.chatSlashListNotHere,
  _ => null,
};

List<SlashCommand> matchSlashCommands(String typed, List<SlashCommand> commands, {int limit = 6}) {
  final String q = typed.toLowerCase();
  if (q.isEmpty) return commands.take(limit).toList();
  final List<SlashCommand> prefix = commands.where((SlashCommand c) => c.name.toLowerCase().startsWith(q)).toList();
  final List<SlashCommand> rest = commands
      .where((SlashCommand c) => !c.name.toLowerCase().startsWith(q) && (c.name.toLowerCase().contains(q) || c.description.toLowerCase().contains(q)))
      .toList();
  return <SlashCommand>[...prefix, ...rest].take(limit).toList();
}
