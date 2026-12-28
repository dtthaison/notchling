import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../app/theme/tokens.dart';
import '../../core/protocol/models.dart';
import '../../l10n/app_localizations.dart';
import '../sessions/sessions_notifier.dart';
import 'chat_notifier.dart';

const String _masked = '***';
const String _cut = '…';

bool _says(String line, String why) {
  final String trimmed = why.trim();
  if (line.trim() == trimmed) return true;
  final String told = trimmed.endsWith(_cut)
      ? trimmed.substring(0, trimmed.length - _cut.length)
      : trimmed;
  int from = 0;
  bool compared = false;
  for (final String part in told.split(_masked)) {
    if (part.trim().isEmpty) continue;
    final int at = line.indexOf(part, from);
    if (at < 0) return false;
    from = at + part.length;
    compared = true;
  }
  return compared;
}

String? turnFailureToSay(String? why, SessionState? state, List<ChatMessage> messages) {
  if (why == null || state == SessionState.running) return null;
  final Iterable<ChatMessage> lastTurn = messages.reversed
      .where((ChatMessage m) => !m.queued)
      .takeWhile((ChatMessage m) => m.role != ChatRole.user);
  final bool said = lastTurn.any(
    (ChatMessage m) => m.role == ChatRole.assistant && _says(m.text, why),
  );
  return said ? null : why;
}

class TurnFailedNotice extends ConsumerWidget {
  const TurnFailedNotice({super.key, required this.sessionId});

  final String sessionId;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final ({String? why, SessionState? state}) session = ref.watch(
      sessionsProvider.select((SessionsState s) {
        final Session? found = s.byId(sessionId);
        return (why: found?.turnFailed, state: found?.state);
      }),
    );
    if (session.why == null) return const SizedBox.shrink();
    final List<ChatMessage> messages = ref.watch(
      chatProvider(sessionId).select((ChatState c) => c.messages),
    );
    final String? why = turnFailureToSay(session.why, session.state, messages);
    if (why == null) return const SizedBox.shrink();
    final Kit kit = Kit.of(context);
    final String text = AppL10n.of(context).chatTurnFailedNotice(why);
    return Semantics(
      liveRegion: true,
      label: text,
      excludeSemantics: true,
      child: Padding(
        padding: const EdgeInsets.symmetric(
          horizontal: Space.md,
          vertical: Space.sm,
        ),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Icon(Icons.warning_amber_outlined, size: 16, color: kit.danger),
            const SizedBox(width: Space.sm),
            Expanded(child: Text(text, style: kit.bodySm)),
          ],
        ),
      ),
    );
  }
}
