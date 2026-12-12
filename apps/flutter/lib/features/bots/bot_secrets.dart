import 'package:flutter/material.dart';
import 'package:intl/intl.dart';

import '../../app/theme/tokens.dart';
import '../../app/widgets/kit.dart';
import '../../core/protocol/json.dart';
import '../../l10n/app_localizations.dart';

class SecretRuleLine {
  const SecretRuleLine({
    required this.entry,
    required this.connector,
    this.owner = 'personal',
    this.until,
    this.usesThisWeek = 0,
    this.ownerTurnsOnly = false,
    this.tainted = false,
  });

  final String entry;
  final String connector;
  final String owner;
  final DateTime? until;
  final int usesThisWeek;
  final bool ownerTurnsOnly;
  final bool tainted;
}

List<SecretRuleLine> parseSecrets(Json data) {
  final Object? raw = data['rules'];
  if (raw is! List) return const <SecretRuleLine>[];
  return <SecretRuleLine>[
    for (final Map<String, Object?> r in raw.whereType<Map<String, Object?>>())
      if (r['entry'] is String && r['connector'] is String)
        SecretRuleLine(
          entry: r['entry']! as String,
          connector: r['connector']! as String,
          owner: r['owner'] is String ? r['owner']! as String : 'personal',
          until: r['until'] is num
              ? DateTime.fromMillisecondsSinceEpoch(
                  (r['until']! as num).toInt(),
                  isUtc: true,
                )
              : null,
          usesThisWeek: r['usesThisWeek'] is num
              ? (r['usesThisWeek']! as num).toInt()
              : 0,
          ownerTurnsOnly: r['ownerTurnsOnly'] == true,
          tainted: r['tainted'] == true,
        ),
  ];
}

class BotSecretsSection extends StatelessWidget {
  const BotSecretsSection({
    super.key,
    required this.secrets,
    required this.onRevoke,
    this.busy = false,
    this.shown = _local,
  });

  final List<SecretRuleLine> secrets;
  final ValueChanged<String> onRevoke;
  final bool busy;
  final DateTime Function(DateTime) shown;

  static DateTime _local(DateTime t) => t.toLocal();

  @override
  Widget build(BuildContext context) {
    final AppL10n l10n = AppL10n.of(context);
    final Kit kit = Kit.of(context);
    final String locale = Localizations.localeOf(context).toString();
    String date(DateTime t) => DateFormat.yMMMd(locale).format(shown(t));
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        Padding(
          padding: const EdgeInsets.fromLTRB(0, Space.lg, 0, Space.sm),
          child: Text(l10n.phoneBotsSecrets, style: kit.heading),
        ),
        if (secrets.isEmpty)
          Text(
            l10n.phoneBotsSecretsEmpty,
            style: kit.bodySm.copyWith(color: kit.textMuted),
          ),
        for (final SecretRuleLine s in secrets)
          Surface(
            padding: const EdgeInsets.all(Space.md),
            child: Row(
              children: <Widget>[
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: <Widget>[
                      Text(
                        <String>[s.entry, s.connector].join(' · '),
                        style: kit.bodySm,
                      ),
                      const SizedBox(height: Space.xs),
                      Text(
                        <String>[
                          if (s.until == null)
                            l10n.phoneBotsSecretForever
                          else
                            l10n.phoneBotsSecretUntil(date(s.until!)),
                          l10n.phoneBotsSecretUses(s.usesThisWeek),
                          if (s.ownerTurnsOnly) l10n.phoneBotsSecretOwnerOnly,
                          if (s.tainted) l10n.phoneBotsSecretTainted,
                        ].join(' · '),
                        style: kit.meta,
                      ),
                    ],
                  ),
                ),
                ConstrainedBox(
                  constraints: const BoxConstraints(
                    minHeight: Metric.minTarget,
                  ),
                  child: TextButton(
                    key: ValueKey<String>('revoke-${s.entry}'),
                    onPressed: busy ? null : () => onRevoke(s.entry),
                    child: Text(l10n.phoneBotsSecretRevoke),
                  ),
                ),
              ],
            ),
          ),
      ],
    );
  }
}
