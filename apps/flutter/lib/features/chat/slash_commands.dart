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

  @override
  SlashCatalog build() {
    final BridgeClient? client = ref.watch(bridgeClientProvider);
    ref.watch(connectedCountProvider);
    if (client != null && client.isConnected) unawaited(_load(client));
    final String? tool = ref.watch(sessionsProvider.select((SessionsState s) => s.byId(sessionId)?.tool));
    return SlashCatalog(commands: (tool ?? 'claude') == 'claude' ? builtInSlashCommands : const <SlashCommand>[]);
  }

  Future<void> _load(BridgeClient client) async {
    try {
      final result = await client.commandsListFull(sessionId);
      if (!ref.mounted) return;
      if (result.commands.isEmpty) {
        if (result.reason != null) {
          state = SlashCatalog(commands: state.commands, reason: result.reason, complete: result.complete);
        }
        return;
      }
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
      debugPrint('SlashCatalogNotifier($sessionId): ${error.code} ${error.message}');
    }
  }
}

(String name, String rest)? parseSlashCommand(String text) {
  final String trimmed = text.trimLeft();
  if (!trimmed.startsWith('/')) return null;
  final String after = trimmed.substring(1).trimLeft();
  if (after.isEmpty) return null;
  final int gap = after.indexOf(RegExp(r'\s'));
  if (gap < 0) return (after, '');
  return (after.substring(0, gap), after.substring(gap).trim());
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
  if (catalog.commands.isEmpty || !catalog.hasRoutes) return null;
  final String lower = parsed.$1.toLowerCase();
  SlashCommand? matched;
  for (final SlashCommand c in catalog.commands) {
    if (c.name.toLowerCase() == lower) {
      matched = c;
      break;
    }
  }
  if (matched == null) {
    return catalog.complete == true ? SlashHold(SlashHoldKind.unknown, '/${parsed.$1}') : null;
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
