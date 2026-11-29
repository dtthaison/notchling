import '../../core/protocol/bots_models.dart';
import '../../l10n/app_localizations.dart';

String botGroupWord(AppL10n l10n, String group) => switch (group) {
  'waiting_for_you' => l10n.phoneBotsGroupWaitingForYou,
  'blocked' => l10n.phoneBotsGroupBlocked,
  'review' => l10n.phoneBotsGroupReview,
  'building' => l10n.phoneBotsGroupBuilding,
  'planning' => l10n.phoneBotsGroupPlanning,
  'parked' => l10n.phoneBotsGroupParked,
  'proposed' => l10n.phoneBotsGroupProposed,
  'done' => l10n.phoneBotsGroupDone,
  'closed' => l10n.phoneBotsGroupClosed,
  _ => l10n.phoneBotsGroupQueued,
};

String botStateWord(AppL10n l10n, String state) =>
    botGroupWord(l10n, botGroupOfState(state));

String botActionWord(AppL10n l10n, BotAction action) => switch (action) {
  BotAction.approve => l10n.phoneBotsActionApprove,
  BotAction.reject => l10n.phoneBotsActionReject,
  BotAction.park => l10n.phoneBotsActionPark,
  BotAction.retry => l10n.phoneBotsActionRetry,
  BotAction.stop => l10n.phoneBotsActionStop,
};

String botTaskWord(AppL10n l10n, String? status) => switch (status) {
  'doing' => l10n.phoneBotsTaskDoing,
  'done' => l10n.phoneBotsTaskDone,
  'skipped' => l10n.phoneBotsTaskSkipped,
  _ => l10n.phoneBotsTaskTodo,
};

String botLogLine(AppL10n l10n, BotLogLine line) {
  final String base = (line.from != null && line.to != null)
      ? l10n.phoneBotsLogState(
          botStateWord(l10n, line.from!),
          botStateWord(l10n, line.to!),
        )
      : l10n.phoneBotsLogOther(line.kind ?? '');
  final String? by = line.by;
  return (by == null || by.isEmpty)
      ? base
      : l10n.phoneBotsJoin(base, l10n.phoneBotsLogBy(by));
}

String joinFacts(AppL10n l10n, List<String> facts) => facts.isEmpty
    ? ''
    : facts.reduce((String all, String next) => l10n.phoneBotsJoin(all, next));
