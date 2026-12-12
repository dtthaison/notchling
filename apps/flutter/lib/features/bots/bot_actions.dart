import 'package:flutter/material.dart';

import '../../app/theme/tokens.dart';
import '../../core/protocol/json.dart';
import '../../l10n/app_localizations.dart';

const int maxTableRows = 50;

const Set<String> phoneAnswers = <String>{'allow_once', 'edit', 'deny'};

const Set<String> shownKinds = <String>{'mail', 'table', 'text'};

class ActionCard {
  const ActionCard({
    required this.id,
    required this.tool,
    required this.actionClass,
    required this.state,
    this.target = '',
    this.kind = '',
    this.to = const <String>[],
    this.cc = const <String>[],
    this.subject = '',
    this.body = '',
    this.columns = const <String>[],
    this.rows = const <List<String>>[],
    this.plan = '',
    this.chat,
    this.initiator = '',
    this.issues,
    this.sha = '',
    this.totalRows = 0,
  });

  final String id;
  final String tool;
  final String actionClass;
  final String state;
  final String target;
  final String kind;
  final List<String> to;
  final List<String> cc;
  final String subject;
  final String body;
  final List<String> columns;
  final List<List<String>> rows;
  final String plan;
  final String? chat;
  final String initiator;
  final int? issues;
  final String sha;
  final int totalRows;

  bool get waiting => state == 'pending';

  bool get shownWhole =>
      shownKinds.contains(kind) &&
      sha.isNotEmpty &&
      (kind != 'table' || totalRows <= maxTableRows);

  bool get editable =>
      waiting && shownWhole && (kind == 'mail' || kind == 'text');

  Json edited(String changed) => switch (kind) {
    'mail' => <String, Object?>{
      'kind': 'mail',
      'to': to,
      'cc': cc,
      'subject': subject,
      'body': changed,
    },
    _ => <String, Object?>{'kind': 'text', 'text': changed},
  };
}

List<String> _strings(Object? raw) =>
    raw is List ? raw.whereType<String>().toList() : const <String>[];

ActionCard? parseActionCard(Object? raw) {
  if (raw is! Map<String, Object?>) return null;
  final Json j = raw;
  final String? id = j.strOrNull('id');
  final String? tool = j.strOrNull('tool');
  final String? state = j.strOrNull('state');
  if (id == null || tool == null || state == null) return null;
  final Object? p = j['payload'];
  final Json payload = p is Map<String, Object?>
      ? p
      : const <String, Object?>{};
  final String kind = payload.strOrNull('kind') ?? '';
  final Object? v = j['verdict'];
  final Object? rawRows = payload['rows'];
  return ActionCard(
    id: id,
    tool: tool,
    actionClass: j.strOrNull('actionClass') ?? 'send',
    state: state,
    target: j.strOrNull('target') ?? '',
    kind: kind,
    to: _strings(payload['to']),
    cc: _strings(payload['cc']),
    subject: payload.strOrNull('subject') ?? '',
    body: kind == 'text'
        ? payload.strOrNull('text') ?? ''
        : payload.strOrNull('body') ?? '',
    columns: _strings(payload['columns']),
    rows: rawRows is List
        ? rawRows.take(maxTableRows).map(_strings).toList()
        : const <List<String>>[],
    plan: j.strOrNull('plan') ?? '',
    chat: j.strOrNull('chat'),
    initiator: j.strOrNull('initiator') ?? '',
    issues: v is Map<String, Object?> && v['issues'] is num
        ? (v['issues'] as num).toInt()
        : null,
    sha: j.strOrNull('payloadSha256') ?? '',
    totalRows: rawRows is List ? rawRows.length : 0,
  );
}

List<ActionCard> parseActionCards(Json data) {
  final Object? raw = data['actions'];
  if (raw is! List) return const <ActionCard>[];
  return raw.map(parseActionCard).whereType<ActionCard>().toList();
}

List<String> answersFor(ActionCard card) => <String>[
  if (card.waiting && card.shownWhole) 'allow_once',
  if (card.editable) 'edit',
  if (card.waiting) 'deny',
];

typedef ActionAnswer =
    void Function(ActionCard card, String answer, Json? payload);

class ActionCardsView extends StatelessWidget {
  const ActionCardsView({
    super.key,
    required this.cards,
    required this.onAnswer,
    this.busy = false,
    this.failed = false,
  });

  final List<ActionCard> cards;
  final ActionAnswer onAnswer;
  final bool busy;
  final bool failed;

  @override
  Widget build(BuildContext context) {
    final AppL10n l10n = AppL10n.of(context);
    final Kit kit = Kit.of(context);
    Widget muted(String text) =>
        Text(text, style: kit.bodySm.copyWith(color: kit.textMuted));
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        if (cards.isEmpty) muted(l10n.phoneBotsActionsEmpty),
        for (final ActionCard c in cards)
          _Card(card: c, onAnswer: onAnswer, busy: busy),
        if (failed)
          Text(
            l10n.phoneBotsActionFailed,
            style: kit.bodySm.copyWith(color: kit.danger),
          ),
        if (cards.isNotEmpty) muted(l10n.phoneBotsActionGrantsOnMac),
      ],
    );
  }
}

class _Card extends StatelessWidget {
  const _Card({required this.card, required this.onAnswer, required this.busy});

  final ActionCard card;
  final ActionAnswer onAnswer;
  final bool busy;

  Future<void> _edit(BuildContext context) async {
    final AppL10n l10n = AppL10n.of(context);
    final String? changed = await showDialog<String>(
      context: context,
      builder: (BuildContext context) =>
          _EditDialog(text: card.body, save: l10n.phoneBotsActionSave),
    );
    if (changed == null || changed == card.body) return;
    onAnswer(card, 'edit', card.edited(changed));
  }

  @override
  Widget build(BuildContext context) {
    final AppL10n l10n = AppL10n.of(context);
    final Kit kit = Kit.of(context);
    Widget field(String label, String value) => Padding(
      padding: const EdgeInsets.only(bottom: Space.xs),
      child: Text.rich(
        TextSpan(
          children: <InlineSpan>[
            TextSpan(
              text: label,
              style: kit.meta.copyWith(color: kit.textMuted),
            ),
            const WidgetSpan(child: SizedBox(width: Space.sm)),
            TextSpan(text: value, style: kit.bodySm),
          ],
        ),
      ),
    );
    String word(String answer) => switch (answer) {
      'allow_once' => l10n.phoneBotsActionAllowOnce,
      'edit' => l10n.phoneBotsActionEdit,
      _ => l10n.phoneBotsActionDeny,
    };
    return Container(
      key: ValueKey<String>('action-${card.id}'),
      margin: const EdgeInsets.only(bottom: Space.md),
      padding: const EdgeInsets.all(Space.md),
      decoration: BoxDecoration(
        color: kit.card,
        borderRadius: BorderRadius.circular(Radii.sm),
        border: Border.all(color: kit.hairline),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Text(card.tool, style: kit.body),
          Padding(
            padding: const EdgeInsets.only(bottom: Space.sm),
            child: Text(
              card.waiting
                  ? l10n.phoneBotsActionWaiting
                  : l10n.phoneBotsActionDraft,
              style: kit.meta.copyWith(
                color: card.waiting ? kit.needs : kit.textMuted,
              ),
            ),
          ),
          if (card.kind == 'mail') ...<Widget>[
            field(l10n.phoneBotsActionTo, card.to.join(', ')),
            if (card.cc.isNotEmpty)
              field(l10n.phoneBotsActionCc, card.cc.join(', ')),
            field(l10n.phoneBotsActionSubject, card.subject),
            Padding(
              padding: const EdgeInsets.only(top: Space.xs),
              child: Text(card.body, style: kit.bodySm),
            ),
          ],
          if (card.kind == 'text') Text(card.body, style: kit.bodySm),
          if (card.kind == 'table')
            SingleChildScrollView(
              scrollDirection: Axis.horizontal,
              child: DataTable(
                headingTextStyle: kit.meta,
                dataTextStyle: kit.bodySm,
                columns: <DataColumn>[
                  for (final String c in card.columns)
                    DataColumn(label: Text(c)),
                ],
                rows: <DataRow>[
                  for (final List<String> r in card.rows)
                    if (r.length == card.columns.length)
                      DataRow(
                        cells: <DataCell>[
                          for (final String cell in r) DataCell(Text(cell)),
                        ],
                      ),
                ],
              ),
            ),
          if (card.plan.isNotEmpty)
            Padding(
              padding: const EdgeInsets.only(top: Space.sm),
              child: field(l10n.phoneBotsActionPlan, card.plan),
            ),
          if (card.issues != null)
            Text(
              l10n.phoneBotsActionJudged(card.issues!),
              style: kit.meta.copyWith(color: kit.textMuted),
            ),
          if (answersFor(card).isNotEmpty)
            Padding(
              padding: const EdgeInsets.only(top: Space.sm),
              child: Wrap(
                spacing: Space.sm,
                runSpacing: Space.xs,
                children: <Widget>[
                  for (final String answer in answersFor(card))
                    ConstrainedBox(
                      constraints: const BoxConstraints(
                        minHeight: Metric.minTarget,
                      ),
                      child: OutlinedButton(
                        key: ValueKey<String>('action-${card.id}-$answer'),
                        onPressed: busy
                            ? null
                            : () => answer == 'edit'
                                  ? _edit(context)
                                  : onAnswer(card, answer, null),
                        child: Text(word(answer)),
                      ),
                    ),
                ],
              ),
            ),
        ],
      ),
    );
  }
}

class _EditDialog extends StatefulWidget {
  const _EditDialog({required this.text, required this.save});

  final String text;
  final String save;

  @override
  State<_EditDialog> createState() => _EditDialogState();
}

class _EditDialogState extends State<_EditDialog> {
  late final TextEditingController _text = TextEditingController(
    text: widget.text,
  );

  @override
  void dispose() {
    _text.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => AlertDialog(
    content: TextField(
      key: const ValueKey<String>('action-edit-text'),
      controller: _text,
      maxLines: 8,
      minLines: 3,
    ),
    actions: <Widget>[
      TextButton(
        onPressed: () => Navigator.of(context).pop(_text.text),
        child: Text(widget.save),
      ),
    ],
  );
}
