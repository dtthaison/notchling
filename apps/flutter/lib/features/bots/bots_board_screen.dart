import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../app/theme/tokens.dart';
import '../../app/widgets/common.dart';
import '../../app/widgets/kit.dart';
import '../../core/protocol/bots_models.dart';
import '../../l10n/app_localizations.dart';
import 'bots_notifier.dart';
import 'bots_room_screen.dart';
import 'bots_words.dart';
import 'personal_bot_screen.dart';

class BotsRow extends ConsumerWidget {
  const BotsRow({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final BotsState board = ref.watch(botsBoardProvider);
    if (!board.visible) return const SizedBox.shrink();
    final AppL10n l10n = AppL10n.of(context);
    final Kit kit = Kit.of(context);
    final int waiting = board.waiting;
    final String line = waiting > 0
        ? l10n.phoneBotsRowWaiting(waiting)
        : l10n.phoneBotsRowIdle;
    return Padding(
      padding: const EdgeInsets.fromLTRB(
        Space.lg,
        Space.xs,
        Space.lg,
        Space.sm,
      ),
      child: Semantics(
        button: true,
        label: l10n.phoneBotsJoin(l10n.phoneBotsTitle, line),
        excludeSemantics: true,
        child: InkWell(
          borderRadius: BorderRadius.circular(Radii.md),
          onTap: () => unawaited(
            Navigator.of(context).push(
              MaterialPageRoute<void>(
                builder: (BuildContext context) => const BotsBoardScreen(),
              ),
            ),
          ),
          child: Surface(
            padding: const EdgeInsets.symmetric(
              horizontal: Space.md,
              vertical: Space.sm,
            ),
            child: ConstrainedBox(
              constraints: const BoxConstraints(minHeight: Metric.minTarget),
              child: Row(
                children: <Widget>[
                  Icon(
                    Icons.smart_toy_outlined,
                    size: 20,
                    color: kit.textMuted,
                  ),
                  const SizedBox(width: Space.md),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      mainAxisSize: MainAxisSize.min,
                      children: <Widget>[
                        Text(l10n.phoneBotsTitle, style: kit.heading),
                        Text(
                          line,
                          style: kit.bodySm.copyWith(
                            color: waiting > 0 ? kit.needs : kit.textMuted,
                          ),
                        ),
                      ],
                    ),
                  ),
                  Icon(Icons.chevron_right, size: 20, color: kit.textMuted),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class BotsBoardScreen extends ConsumerWidget {
  const BotsBoardScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final AppL10n l10n = AppL10n.of(context);
    final Kit kit = Kit.of(context);
    final BotsState board = ref.watch(botsBoardProvider);
    return Scaffold(
      appBar: AppBar(
        backgroundColor: kit.sidebar,
        title: Text(l10n.phoneBotsTitle, style: kit.titleMd),
        actions: <Widget>[
          IconButton(
            key: const ValueKey<String>('personal-bots'),
            tooltip: l10n.phoneBotsPersonalOpen,
            icon: const Icon(Icons.face_outlined),
            onPressed: () => unawaited(
              Navigator.of(context).push(
                MaterialPageRoute<void>(
                  builder: (BuildContext context) => const PersonalBotScreen(),
                ),
              ),
            ),
          ),
        ],
      ),
      body: SafeArea(child: _body(context, ref, l10n, board)),
    );
  }

  Widget _body(
    BuildContext context,
    WidgetRef ref,
    AppL10n l10n,
    BotsState board,
  ) {
    if (board.phase == BotsPhase.loading) return const SkeletonRows();
    if (board.phase == BotsPhase.unsupported ||
        (board.phase == BotsPhase.error && board.items.isEmpty)) {
      return ErrorState(
        message: l10n.phoneBotsLoadFailed,
        onRetry: () =>
            unawaited(ref.read(botsBoardProvider.notifier).refresh()),
      );
    }
    if (board.items.isEmpty) {
      return RefreshIndicator(
        onRefresh: () => ref.read(botsBoardProvider.notifier).refresh(),
        child: ListView(
          children: <Widget>[
            StateMessage(
              icon: Icons.smart_toy_outlined,
              title: l10n.phoneBotsEmptyTitle,
              body: l10n.phoneBotsEmptyBody,
            ),
          ],
        ),
      );
    }
    return RefreshIndicator(
      onRefresh: () => ref.read(botsBoardProvider.notifier).refresh(),
      child: ListView(
        padding: const EdgeInsets.fromLTRB(
          Space.lg,
          Space.lg,
          Space.lg,
          Space.xl,
        ),
        children: <Widget>[
          for (final String group in botGroups)
            if (board.inGroup(group).isNotEmpty) ...<Widget>[
              PanelTitle(
                l10n.phoneBotsGroupCount(
                  botGroupWord(l10n, group),
                  board.inGroup(group).length.toString(),
                ),
              ),
              const SizedBox(height: Space.sm),
              for (final BotItem item in board.inGroup(group))
                BotItemRow(item: item),
              const SizedBox(height: Space.md),
            ],
        ],
      ),
    );
  }
}

class BotItemRow extends StatelessWidget {
  const BotItemRow({super.key, required this.item});

  final BotItem item;

  @override
  Widget build(BuildContext context) {
    final AppL10n l10n = AppL10n.of(context);
    final Kit kit = Kit.of(context);
    final List<String> facts = <String>[
      botGroupWord(l10n, item.group),
      if (botRowStepWord(l10n, item.detail) case final String step) step,
      if (item.held) l10n.phoneBotsHeld,
      if (item.tasksTotal != null && item.tasksTotal! > 0)
        l10n.phoneBotsTasks(
          (item.tasksDone ?? 0).toString(),
          item.tasksTotal.toString(),
        ),
      if (item.issue != null) l10n.phoneBotsIssue(item.issue!),
      if (item.owner != null) l10n.phoneBotsOwner(item.owner!),
    ];
    return Padding(
      padding: const EdgeInsets.only(bottom: Space.sm),
      child: Semantics(
        button: true,
        label: l10n.phoneBotsJoin(item.label, joinFacts(l10n, facts)),
        excludeSemantics: true,
        child: InkWell(
          borderRadius: BorderRadius.circular(Radii.md),
          onTap: () => unawaited(
            Navigator.of(context).push(
              MaterialPageRoute<void>(
                builder: (BuildContext context) =>
                    BotsRoomScreen(itemId: item.id),
              ),
            ),
          ),
          child: Surface(
            padding: const EdgeInsets.all(Space.md),
            child: ConstrainedBox(
              constraints: const BoxConstraints(minHeight: Metric.minTarget),
              child: Row(
                children: <Widget>[
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        Text(item.label, style: kit.heading),
                        const SizedBox(height: Space.xs),
                        Text(joinFacts(l10n, facts), style: kit.meta),
                      ],
                    ),
                  ),
                  Icon(Icons.chevron_right, size: 20, color: kit.textMuted),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}
