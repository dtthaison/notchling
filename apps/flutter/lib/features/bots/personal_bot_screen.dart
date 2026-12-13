import 'dart:async';

import 'package:flutter/material.dart';
import 'package:intl/intl.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../app/theme/tokens.dart';
import '../../app/widgets/kit.dart';
import '../../core/net/bridge_client.dart';
import '../../core/protocol/json.dart';
import '../../core/protocol/models.dart';
import '../../l10n/app_localizations.dart';
import '../connection/connection.dart';
import '../sessions/bot_badge.dart';
import '../sessions/sessions_notifier.dart';
import 'bot_actions.dart';
import 'bot_secrets.dart';
import 'bots_api.dart';

class MemoryLine {
  const MemoryLine({required this.text, this.core = false});

  final String text;
  final bool core;
}

class EpisodeLine {
  const EpisodeLine({required this.title, required this.when, this.turns = 0});

  final String title;
  final DateTime when;
  final int turns;
}

class JournalLine {
  const JournalLine({required this.at, required this.step, this.trigger = ''});

  final DateTime at;
  final String step;
  final String trigger;
}

class PersonalBotData {
  const PersonalBotData({
    required this.bot,
    this.memory = const <MemoryLine>[],
    this.episodes = const <EpisodeLine>[],
    this.day = '',
    this.journal = const <JournalLine>[],
  });

  final BotBadge bot;
  final List<MemoryLine> memory;
  final List<EpisodeLine> episodes;
  final String day;
  final List<JournalLine> journal;
}

DateTime _ms(Object? raw) => DateTime.fromMillisecondsSinceEpoch(
  raw is num ? raw.toInt() : 0,
  isUtc: true,
);

List<Map<String, Object?>> _rows(Object? raw) => raw is List
    ? raw.whereType<Map<String, Object?>>().toList()
    : const <Map<String, Object?>>[];

PersonalBotData parsePersonalBot(BotBadge bot, Json memory, Json journal) {
  return PersonalBotData(
    bot: bot,
    memory: <MemoryLine>[
      for (final Map<String, Object?> e in _rows(memory['entries']))
        if (e['text'] is String)
          MemoryLine(text: e['text']! as String, core: e['core'] == true),
    ],
    episodes: <EpisodeLine>[
      for (final Map<String, Object?> e in _rows(memory['episodes']))
        EpisodeLine(
          title: e['title'] is String ? e['title']! as String : '',
          when: _ms(e['when']),
          turns: e['turns'] is num ? (e['turns']! as num).toInt() : 0,
        ),
    ],
    day: journal['day'] is String ? journal['day']! as String : '',
    journal: <JournalLine>[
      for (final Map<String, Object?> s in _rows(journal['steps']))
        JournalLine(
          at: _ms(s['at']),
          step: s['step'] is String ? s['step']! as String : '',
          trigger: s['trigger'] is String ? s['trigger']! as String : '',
        ),
    ],
  );
}

DateTime _local(DateTime t) => t.toLocal();

String episodeTitle(String raw) {
  final String line = raw
      .split('\n')
      .firstWhere((String l) => l.trim().isNotEmpty, orElse: () => '');
  final String t = line.trim();
  return t.startsWith('- ') ? t.substring(2) : t;
}

String stepWords(AppL10n l10n, String step) => switch (step) {
  'routine_started' => l10n.phoneBotsStepRoutineStarted,
  'routine_ended' => l10n.phoneBotsStepRoutineEnded,
  'routine_dropped_stale' => l10n.phoneBotsStepRoutineDropped,
  'routine_timed_out' => l10n.phoneBotsStepRoutineTimedOut,
  'routine_retry' => l10n.phoneBotsStepRoutineRetry,
  'reminder_posted' => l10n.phoneBotsStepReminder,
  'started' => l10n.phoneBotsStepChatStarted,
  'answered' => l10n.phoneBotsStepChatEnded,
  'refused' => l10n.phoneBotsStepChatRefused,
  'interrupted' => l10n.phoneBotsStepChatStopped,
  'parked' => l10n.phoneBotsStepChatHeld,
  'failed' => l10n.phoneBotsStepChatFailed,
  _ => l10n.phoneBotsStepOther,
};

class PersonalBotView extends StatelessWidget {
  const PersonalBotView({
    super.key,
    required this.data,
    required this.onStopAll,
    this.stopped,
    this.busy = false,
    this.shown = _local,
    this.actions,
    this.onAnswer,
    this.answerFailed = false,
    this.secrets,
    this.onRevoke,
  });

  final PersonalBotData data;
  final VoidCallback onStopAll;
  final List<SecretRuleLine>? secrets;
  final ValueChanged<String>? onRevoke;
  final int? stopped;
  final bool busy;
  final DateTime Function(DateTime) shown;
  final List<ActionCard>? actions;
  final ActionAnswer? onAnswer;
  final bool answerFailed;

  @override
  Widget build(BuildContext context) {
    final AppL10n l10n = AppL10n.of(context);
    final Kit kit = Kit.of(context);
    final String locale = Localizations.localeOf(context).toString();
    String clock(DateTime t) => DateFormat.Hm(locale).format(shown(t));
    String date(DateTime t) => DateFormat.yMMMd(locale).format(shown(t));
    Widget heading(String text) => Padding(
      padding: const EdgeInsets.fromLTRB(0, Space.lg, 0, Space.sm),
      child: Text(text, style: kit.heading),
    );
    Widget muted(String text) =>
        Text(text, style: kit.bodySm.copyWith(color: kit.textMuted));
    return ListView(
      padding: const EdgeInsets.all(Space.lg),
      children: <Widget>[
        Row(
          children: <Widget>[
            BotBadgeSlot(bot: data.bot),
            const Spacer(),
            ConstrainedBox(
              constraints: const BoxConstraints(minHeight: Metric.minTarget),
              child: OutlinedButton.icon(
                key: const ValueKey<String>('stop-all'),
                onPressed: busy ? null : onStopAll,
                icon: const Icon(Icons.stop_circle_outlined),
                label: Text(l10n.phoneBotsStopAll),
              ),
            ),
          ],
        ),
        if (stopped != null)
          Padding(
            padding: const EdgeInsets.only(top: Space.sm),
            child: muted(l10n.phoneBotsStopAllDone(stopped!)),
          ),
        if (actions != null && onAnswer != null) ...<Widget>[
          heading(l10n.phoneBotsActions),
          ActionCardsView(
            cards: actions!,
            onAnswer: onAnswer!,
            busy: busy,
            failed: answerFailed,
          ),
        ],
        if (secrets != null)
          BotSecretsSection(
            secrets: secrets!,
            busy: busy,
            shown: shown,
            onRevoke: onRevoke ?? (_) {},
          ),
        heading(l10n.phoneBotsMemory),
        if (data.memory.isEmpty) muted(l10n.phoneBotsMemoryEmpty),
        for (final MemoryLine m in data.memory)
          Padding(
            padding: const EdgeInsets.only(bottom: Space.xs),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Icon(
                  m.core ? Icons.push_pin_outlined : Icons.notes_outlined,
                  size: 16,
                  color: kit.textMuted,
                ),
                const SizedBox(width: Space.sm),
                Expanded(child: Text(m.text, style: kit.bodySm)),
              ],
            ),
          ),
        heading(l10n.phoneBotsEpisodes),
        for (final EpisodeLine e in data.episodes)
          Surface(
            padding: const EdgeInsets.all(Space.md),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Text(episodeTitle(e.title), style: kit.bodySm),
                const SizedBox(height: Space.xs),
                Text(
                  l10n.phoneBotsJoin(
                    date(e.when),
                    l10n.phoneBotsEpisodeTurns(e.turns),
                  ),
                  style: kit.meta,
                ),
              ],
            ),
          ),
        heading(l10n.phoneBotsJoin(l10n.phoneBotsJournal, data.day)),
        if (data.journal.isEmpty) muted(l10n.phoneBotsJournalEmpty),
        for (final JournalLine s in data.journal)
          Padding(
            padding: const EdgeInsets.only(bottom: Space.xs),
            child: Row(
              children: <Widget>[
                Text(clock(s.at), style: kit.meta),
                const SizedBox(width: Space.md),
                Expanded(
                  child: Text(
                    s.step.startsWith('routine_') && s.trigger.isNotEmpty
                        ? l10n.phoneBotsJoin(stepWords(l10n, s.step), s.trigger)
                        : stepWords(l10n, s.step),
                    style: kit.bodySm,
                  ),
                ),
              ],
            ),
          ),
      ],
    );
  }
}

BotBadge personalBotOf(List<Session> sessions) {
  for (final Session s in sessions) {
    if (s.bot != null) return s.bot!;
  }
  return const BotBadge(name: 'assistant');
}

class PersonalBotScreen extends ConsumerStatefulWidget {
  const PersonalBotScreen({super.key});

  @override
  ConsumerState<PersonalBotScreen> createState() => _PersonalBotScreenState();
}

class _PersonalBotScreenState extends ConsumerState<PersonalBotScreen> {
  PersonalBotData? _data;
  bool _failed = false;
  bool _busy = false;
  int? _stopped;
  String? _key;
  List<ActionCard>? _actions;
  bool _answerFailed = false;
  List<SecretRuleLine>? _secrets;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    final BridgeClient? client = ref.read(bridgeClientProvider);
    final BotBadge bot = personalBotOf(ref.read(sessionsProvider).sessions);
    if (client == null) {
      setState(() => _failed = true);
      return;
    }
    try {
      final Json memory = await client.botsMemory(bot.name);
      final Json journal = await client.botsJournal(bot.name);
      if (!mounted) return;
      setState(() => _data = parsePersonalBot(bot, memory, journal));
      await _loadActions(client, bot.name);
    } on BridgeException {
      if (!mounted) return;
      setState(() => _failed = true);
      return;
    }
    await _loadSecrets(client, bot);
  }

  Future<void> _loadSecrets(BridgeClient client, BotBadge bot) async {
    try {
      final List<SecretRuleLine> rows = parseSecrets(
        await client.botsSecrets(bot.name),
      );
      if (!mounted) return;
      setState(() => _secrets = rows);
    } on BridgeException {
      if (!mounted) return;
      setState(() => _secrets = null);
    }
  }

  Future<void> _revoke(String entry) async {
    final AppL10n l10n = AppL10n.of(context);
    final bool? yes = await showDialog<bool>(
      context: context,
      builder: (BuildContext context) => AlertDialog(
        content: Text(l10n.phoneBotsSecretRevokeConfirm(entry)),
        actions: <Widget>[
          TextButton(
            onPressed: () => Navigator.of(context).pop(false),
            child: Text(l10n.phoneBotsStopAllCancel),
          ),
          TextButton(
            onPressed: () => Navigator.of(context).pop(true),
            child: Text(l10n.phoneBotsSecretRevoke),
          ),
        ],
      ),
    );
    final BridgeClient? client = ref.read(bridgeClientProvider);
    final PersonalBotData? data = _data;
    if (yes != true || client == null || data == null || !mounted) return;
    final ScaffoldMessengerState messenger = ScaffoldMessenger.of(context);
    setState(() => _busy = true);
    try {
      await client.botsSecretsRevoke(data.bot.name, entry, key: freshBotKey());
      messenger.showSnackBar(
        SnackBar(content: Text(l10n.phoneBotsSecretRevoked(entry))),
      );
    } on BridgeException {
      messenger.showSnackBar(
        SnackBar(content: Text(l10n.phoneBotsSecretRevokeFailed(entry))),
      );
    }
    if (!mounted) return;
    setState(() => _busy = false);
    await _loadSecrets(client, data.bot);
  }

  Future<void> _loadActions(BridgeClient client, String bot) async {
    try {
      final Json data = await client.botsActions(bot);
      if (!mounted) return;
      setState(() => _actions = parseActionCards(data));
    } on BridgeException {
      if (!mounted) return;
      setState(() => _actions = null);
    }
  }

  Future<void> _answer(ActionCard card, String answer, Json? payload) async {
    final BridgeClient? client = ref.read(bridgeClientProvider);
    final BotBadge bot = personalBotOf(ref.read(sessionsProvider).sessions);
    if (client == null) return;
    setState(() {
      _busy = true;
      _answerFailed = false;
    });
    try {
      await client.botsActionDecide(
        bot.name,
        card.id,
        answer,
        payload: payload,
        expectedSha256: card.sha,
      );
    } on BridgeException {
      if (mounted) setState(() => _answerFailed = true);
    }
    if (!mounted) return;
    setState(() => _busy = false);
    await _loadActions(client, bot.name);
  }

  Future<void> _stopAll() async {
    final AppL10n l10n = AppL10n.of(context);
    final bool? yes = await showDialog<bool>(
      context: context,
      builder: (BuildContext context) => AlertDialog(
        content: Text(l10n.phoneBotsStopAllConfirm),
        actions: <Widget>[
          TextButton(
            onPressed: () => Navigator.of(context).pop(false),
            child: Text(l10n.phoneBotsStopAllCancel),
          ),
          TextButton(
            onPressed: () => Navigator.of(context).pop(true),
            child: Text(l10n.phoneBotsStopAll),
          ),
        ],
      ),
    );
    final BridgeClient? client = ref.read(bridgeClientProvider);
    if (yes != true || client == null || !mounted) return;
    _key ??= freshBotKey();
    setState(() => _busy = true);
    try {
      final int n = await client.botsStopAll(key: _key!);
      _key = null;
      if (!mounted) return;
      setState(() {
        _busy = false;
        _stopped = n;
      });
    } on BridgeException {
      if (!mounted) return;
      setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final AppL10n l10n = AppL10n.of(context);
    final Kit kit = Kit.of(context);
    final PersonalBotData? data = _data;
    return Scaffold(
      appBar: AppBar(
        backgroundColor: kit.sidebar,
        title: Text(l10n.phoneBotsPersonalTitle, style: kit.titleMd),
      ),
      body: SafeArea(
        child: _failed
            ? Center(
                child: Text(l10n.phoneBotsPersonalFailed, style: kit.bodySm),
              )
            : data == null
            ? const Center(child: CircularProgressIndicator())
            : PersonalBotView(
                data: data,
                busy: _busy,
                stopped: _stopped,
                actions: _actions,
                answerFailed: _answerFailed,
                onAnswer: (ActionCard c, String a, Json? p) =>
                    unawaited(_answer(c, a, p)),
                onStopAll: () => unawaited(_stopAll()),
                secrets: _secrets,
                onRevoke: (String entry) => unawaited(_revoke(entry)),
              ),
      ),
    );
  }
}
