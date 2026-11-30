import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../app/theme/tokens.dart';
import '../../app/widgets/common.dart';
import '../../core/net/bridge_client.dart';
import '../../core/protocol/bots_models.dart';
import '../../l10n/app_localizations.dart';
import '../connection/bridge_errors.dart';
import '../connection/connection.dart';
import 'bots_api.dart';
import 'bots_notifier.dart';
import 'bots_words.dart';

class BotsRoomScreen extends ConsumerStatefulWidget {
  const BotsRoomScreen({super.key, required this.itemId});

  final String itemId;

  @override
  ConsumerState<BotsRoomScreen> createState() => _BotsRoomScreenState();
}

class _BotsRoomScreenState extends ConsumerState<BotsRoomScreen> {
  final TextEditingController _note = TextEditingController();
  bool _copied = false;

  @override
  void dispose() {
    _note.dispose();
    super.dispose();
  }

  Future<void> _send() async {
    final bool sent = await ref
        .read(botRoomProvider(widget.itemId).notifier)
        .steer(_note.text);
    if (sent && mounted) _note.clear();
  }

  @override
  Widget build(BuildContext context) {
    final AppL10n l10n = AppL10n.of(context);
    final Kit kit = Kit.of(context);
    final BotRoomState state = ref.watch(botRoomProvider(widget.itemId));
    final BotRoom? room = state.room;
    return Scaffold(
      appBar: AppBar(
        backgroundColor: kit.sidebar,
        title: Text(
          room?.item.label ?? l10n.phoneBotsTitle,
          style: kit.titleMd,
        ),
      ),
      body: SafeArea(
        child: room == null
            ? (state.loading
                  ? const SkeletonRows()
                  : ErrorState(
                      message: l10n.phoneBotsRoomLoadFailed,
                      onRetry: () => unawaited(
                        ref
                            .read(botRoomProvider(widget.itemId).notifier)
                            .refresh(),
                      ),
                    ))
            : RefreshIndicator(
                onRefresh: () =>
                    ref.read(botRoomProvider(widget.itemId).notifier).refresh(),
                child: ListView(
                  padding: const EdgeInsets.fromLTRB(
                    Space.lg,
                    Space.lg,
                    Space.lg,
                    Space.xl,
                  ),
                  children: <Widget>[
                    ..._head(l10n, kit, room.item, state),
                    if (room.item.progress != null) ...<Widget>[
                      const SizedBox(height: Space.lg),
                      ..._progress(l10n, kit, room.item),
                    ],
                    if (room.item.proofReady) ...<Widget>[
                      const SizedBox(height: Space.lg),
                      ..._proof(l10n, kit, state),
                    ],
                    const SizedBox(height: Space.lg),
                    PanelTitle(l10n.phoneBotsRoomTasks),
                    const SizedBox(height: Space.sm),
                    if (room.tasks.isEmpty)
                      Text(l10n.phoneBotsRoomNone, style: kit.bodySm)
                    else
                      for (final BotTask task in room.tasks)
                        _task(l10n, kit, task),
                    const SizedBox(height: Space.lg),
                    PanelTitle(l10n.phoneBotsRoomLog),
                    const SizedBox(height: Space.sm),
                    if (room.events.isEmpty)
                      Text(l10n.phoneBotsRoomNone, style: kit.bodySm)
                    else
                      for (final BotLogLine line in room.events)
                        _log(l10n, kit, line),
                    if (room.hasMore)
                      Padding(
                        padding: const EdgeInsets.only(top: Space.xs),
                        child: Text(l10n.phoneBotsRoomMore, style: kit.meta),
                      ),
                    const SizedBox(height: Space.lg),
                    PanelTitle(l10n.phoneBotsRoomNotes),
                    const SizedBox(height: Space.sm),
                    if (room.notes.isEmpty)
                      Text(l10n.phoneBotsRoomNone, style: kit.bodySm)
                    else
                      for (final BotNote note in room.notes)
                        _noteRow(l10n, kit, note),
                    const SizedBox(height: Space.md),
                    _noteBox(l10n, kit, state),
                    const SizedBox(height: Space.lg),
                    PanelTitle(l10n.phoneBotsRoomOutputs),
                    const SizedBox(height: Space.sm),
                    if (state.outputs.isEmpty)
                      Text(l10n.phoneBotsRoomNone, style: kit.bodySm)
                    else
                      for (final BotOutput output in state.outputs)
                        _output(l10n, kit, output),
                  ],
                ),
              ),
      ),
    );
  }

  List<Widget> _head(AppL10n l10n, Kit kit, BotItem item, BotRoomState state) {
    final List<BotAction> actions = item.actions;
    final BridgeException? error = state.actionError;
    return <Widget>[
      Text(item.label, style: kit.title),
      const SizedBox(height: Space.xs),
      Text(
        joinFacts(l10n, <String>[
          botGroupWord(l10n, item.group),
          if (botStepWord(l10n, item.detail) case final String step) step,
          if (item.held) l10n.phoneBotsHeld,
        ]),
        style: kit.meta,
      ),
      if (item.progress == null &&
          item.detail != null &&
          item.detail!.isNotEmpty &&
          botStepWord(l10n, item.detail) == null) ...<Widget>[
        const SizedBox(height: Space.sm),
        Text(item.detail!, style: kit.body),
      ],
      if (actions.isNotEmpty || item.planWaiting) ...<Widget>[
        const SizedBox(height: Space.md),
        Wrap(
          spacing: Space.sm,
          runSpacing: Space.sm,
          children: <Widget>[
            if (item.planWaiting)
              SecondaryButton(
                label: l10n.phoneBotsPlanOpenOnMac,
                icon: Icons.laptop_mac,
                onPressed: null,
              ),
            for (final BotAction action in actions)
              SecondaryButton(
                label: botActionWord(l10n, action),
                semanticLabel: l10n.phoneBotsJoin(
                  botActionWord(l10n, action),
                  item.label,
                ),
                onPressed: state.busy
                    ? null
                    : () => unawaited(
                        ref
                            .read(botRoomProvider(widget.itemId).notifier)
                            .act(action),
                      ),
              ),
          ],
        ),
      ],
      if (error != null) ...<Widget>[
        const SizedBox(height: Space.sm),
        Text(
          bridgeErrorLine(l10n, error),
          style: kit.bodySm.copyWith(color: kit.danger),
        ),
      ],
    ];
  }

  List<Widget> _progress(AppL10n l10n, Kit kit, BotItem item) {
    final BotProgress progress = item.progress!;
    final BotPr? pr = item.pullRequest;
    final String? step = botStepWord(l10n, progress.detail ?? item.detail);
    final int? until = progress.parkedUntil;
    final List<String> facts = botProgressFacts(l10n, item);
    String when(int ms) {
      final DateTime at = DateTime.fromMillisecondsSinceEpoch(ms);
      final MaterialLocalizations loc = MaterialLocalizations.of(context);
      return <String>[
        loc.formatShortDate(at),
        loc.formatTimeOfDay(TimeOfDay.fromDateTime(at)),
      ].join(' ');
    }

    return <Widget>[
      PanelTitle(l10n.phoneBotsRoomProgress),
      const SizedBox(height: Space.sm),
      if (step != null)
        Padding(
          padding: const EdgeInsets.only(bottom: Space.xs),
          child: Row(
            children: <Widget>[
              Icon(Icons.timelapse, size: 16, color: kit.textMuted),
              const SizedBox(width: Space.sm),
              Expanded(child: Text(step, style: kit.body)),
            ],
          ),
        ),
      if (until != null)
        Text(l10n.phoneBotsParkedUntil(when(until)), style: kit.bodySm),
      for (final String fact in facts)
        Padding(
          padding: const EdgeInsets.only(bottom: Space.xs),
          child: Text(fact, style: kit.bodySm),
        ),
      if (pr != null) ...<Widget>[
        const SizedBox(height: Space.xs),
        Text(
          pr.draft
              ? l10n.phoneBotsPrDraft(pr.number.toString())
              : l10n.phoneBotsPrReady(pr.number.toString()),
          style: kit.body,
        ),
        SelectableText(pr.url, style: kit.meta),
        const SizedBox(height: Space.sm),
        Align(
          alignment: Alignment.centerLeft,
          child: SecondaryButton(
            label: l10n.phoneBotsPrCopy,
            icon: Icons.link,
            onPressed: () => unawaited(_copy(pr.url)),
          ),
        ),
        if (_copied)
          Padding(
            padding: const EdgeInsets.only(top: Space.xs),
            child: Text(l10n.phoneBotsPrCopied, style: kit.bodySm),
          ),
      ],
    ];
  }

  Future<void> _copy(String url) async {
    await Clipboard.setData(ClipboardData(text: url));
    if (mounted) setState(() => _copied = true);
  }

  List<Widget> _proof(AppL10n l10n, Kit kit, BotRoomState state) {
    final BotProof? proof = state.proof;
    return <Widget>[
      PanelTitle(l10n.phoneBotsRoomProof),
      const SizedBox(height: Space.sm),
      if (proof == null)
        Text(
          state.proofFailed
              ? l10n.phoneBotsProofFailed
              : l10n.phoneBotsProofLoading,
          style: kit.bodySm,
        )
      else
        for (final String line in botProofLines(l10n, proof))
          Padding(
            padding: const EdgeInsets.only(bottom: Space.xs),
            child: Text(line, style: kit.bodySm),
          ),
    ];
  }

  Widget _task(AppL10n l10n, Kit kit, BotTask task) => Padding(
    padding: const EdgeInsets.only(bottom: Space.xs),
    child: Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        Icon(
          task.status == 'done'
              ? Icons.check_circle_outline
              : Icons.radio_button_unchecked,
          size: 16,
          color: kit.textMuted,
        ),
        const SizedBox(width: Space.sm),
        Expanded(child: Text(task.title ?? '', style: kit.body)),
        const SizedBox(width: Space.sm),
        Text(botTaskWord(l10n, task.status), style: kit.meta),
      ],
    ),
  );

  Widget _log(AppL10n l10n, Kit kit, BotLogLine line) => Padding(
    padding: const EdgeInsets.only(bottom: Space.xs),
    child: Text(botLogLine(l10n, line), style: kit.bodySm),
  );

  Widget _noteRow(AppL10n l10n, Kit kit, BotNote note) {
    final String text = (note.text != null && note.text!.isNotEmpty)
        ? note.text!
        : l10n.phoneBotsLogOther(note.kind ?? '');
    final String by = note.by ?? '';
    return Padding(
      padding: const EdgeInsets.only(bottom: Space.sm),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Text(text, style: kit.body),
          if (by.isNotEmpty) Text(l10n.phoneBotsLogBy(by), style: kit.meta),
        ],
      ),
    );
  }

  Widget _noteBox(AppL10n l10n, Kit kit, BotRoomState state) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: <Widget>[
      TextField(
        controller: _note,
        minLines: 2,
        maxLines: 6,
        maxLength: 2000,
        textInputAction: TextInputAction.newline,
        style: kit.body,
        decoration: InputDecoration(hintText: l10n.phoneBotsNoteHint),
      ),
      const SizedBox(height: Space.sm),
      Align(
        alignment: Alignment.centerLeft,
        child: PrimaryButton(
          label: l10n.phoneBotsNoteSend,
          icon: Icons.send,
          onPressed: state.busy ? null : () => unawaited(_send()),
        ),
      ),
      if (state.noteSent)
        Padding(
          padding: const EdgeInsets.only(top: Space.xs),
          child: Text(l10n.phoneBotsNoteSent, style: kit.bodySm),
        ),
    ],
  );

  Widget _output(AppL10n l10n, Kit kit, BotOutput output) {
    final String bot = output.bot ?? '';
    final String label = l10n.phoneBotsOutputLabel(
      output.kind ?? output.id,
      bot,
    );
    return Padding(
      padding: const EdgeInsets.only(bottom: Space.sm),
      child: SecondaryButton(
        label: bot.isEmpty ? (output.kind ?? output.id) : label,
        icon: Icons.description_outlined,
        onPressed: () => unawaited(
          showModalBottomSheet<void>(
            context: context,
            isScrollControlled: true,
            builder: (BuildContext context) => OutputSheet(outputId: output.id),
          ),
        ),
      ),
    );
  }
}

class OutputSheet extends ConsumerStatefulWidget {
  const OutputSheet({super.key, required this.outputId});

  final String outputId;

  @override
  ConsumerState<OutputSheet> createState() => _OutputSheetState();
}

class _OutputSheetState extends ConsumerState<OutputSheet> {
  Future<({String text, bool truncated})>? _load;

  @override
  void initState() {
    super.initState();
    final BridgeClient? client = ref.read(bridgeClientProvider);
    _load = client == null
        ? Future<({String text, bool truncated})>.error(
            const BridgeException('disconnected', ''),
          )
        : client.outputGet(widget.outputId);
  }

  @override
  Widget build(BuildContext context) {
    final AppL10n l10n = AppL10n.of(context);
    final Kit kit = Kit.of(context);
    return SafeArea(
      child: ConstrainedBox(
        constraints: BoxConstraints(
          maxHeight: MediaQuery.sizeOf(context).height * 0.8,
        ),
        child: Padding(
          padding: const EdgeInsets.all(Space.lg),
          child: FutureBuilder<({String text, bool truncated})>(
            future: _load,
            builder:
                (
                  BuildContext context,
                  AsyncSnapshot<({String text, bool truncated})> snapshot,
                ) {
                  final Object? error = snapshot.error;
                  return Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    mainAxisSize: MainAxisSize.min,
                    children: <Widget>[
                      Text(l10n.phoneBotsOutputTitle, style: kit.title),
                      const SizedBox(height: Space.md),
                      if (error != null)
                        Text(
                          error is BridgeException
                              ? bridgeErrorLine(l10n, error)
                              : l10n.phoneBotsOutputFailed,
                          style: kit.bodySm.copyWith(color: kit.danger),
                        )
                      else if (!snapshot.hasData)
                        const Center(child: CircularProgressIndicator())
                      else ...<Widget>[
                        Flexible(
                          child: SingleChildScrollView(
                            child: SelectableText(
                              snapshot.data!.text,
                              style: kit.body,
                            ),
                          ),
                        ),
                        if (snapshot.data!.truncated)
                          Padding(
                            padding: const EdgeInsets.only(top: Space.sm),
                            child: Text(
                              l10n.phoneBotsOutputTruncated,
                              style: kit.meta,
                            ),
                          ),
                      ],
                    ],
                  );
                },
          ),
        ),
      ),
    );
  }
}
