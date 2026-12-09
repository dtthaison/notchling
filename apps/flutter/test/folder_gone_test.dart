import 'package:agent_console/core/protocol/models.dart';
import 'package:agent_console/features/chat/folder_gone_notice.dart';
import 'package:agent_console/features/sessions/session_row.dart';
import 'package:agent_console/features/sessions/sessions_notifier.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:flutter_test/flutter_test.dart';

import 'support/harness.dart';

final DateTime _now = DateTime(2026, 11, 2, 12);

Map<String, Object?> _wire({Object? folderGone}) => <String, Object?>{
  'id': 's1',
  'name': 'Build the parser',
  'project': 'parser',
  'cwd': '/work/parser',
  'entrypoint': 'cli',
  'state': 'done',
  'control': 'viewOnly',
  'lastActivity': _now.subtract(const Duration(minutes: 3)).millisecondsSinceEpoch.toDouble(),
  'folderGone': ?folderGone,
};

class _Sessions extends SessionsNotifier {
  _Sessions(this.session);
  final Session session;

  @override
  SessionsState build() => SessionsState(phase: LoadPhase.ready, sessions: <Session>[session]);
}

Widget _notice(Session session) => ProviderScope(
  key: UniqueKey(),
  overrides: <Override>[sessionsProvider.overrideWith(() => _Sessions(session))],
  child: host(const FolderGoneNotice(sessionId: 's1')),
);

void main() {
  test('folder_gone_is_read_only_when_true', () {
    expect(Session.fromJson(_wire(folderGone: true)).folderGone, isTrue);
    for (final Object? value in <Object?>[null, false, 'true', 1, <Object?>[]]) {
      expect(Session.fromJson(_wire(folderGone: value)).folderGone, isFalse, reason: '$value');
    }
    expect(Session.fromJson(_wire()).folderGone, isFalse);
  });

  testWidgets('the_row_says_the_folder_is_missing', (WidgetTester tester) async {
    await tester.pumpWidget(host(SessionRow(session: Session.fromJson(_wire(folderGone: true)), now: _now, onTap: () {})));
    expect(find.textContaining('Folder missing', findRichText: true), findsOneWidget);
    expect(find.bySemanticsLabel(RegExp('Folder missing')), findsOneWidget);
    await tester.pumpWidget(host(SessionRow(session: Session.fromJson(_wire()), now: _now, onTap: () {})));
    expect(find.textContaining('Folder missing', findRichText: true), findsNothing);
  });

  testWidgets('the_conversation_names_the_missing_folder', (WidgetTester tester) async {
    await tester.pumpWidget(_notice(Session.fromJson(_wire(folderGone: true))));
    expect(find.text("This session's folder is gone: /work/parser"), findsOneWidget);
    await tester.pumpWidget(_notice(Session.fromJson(_wire())));
    expect(find.textContaining('folder is gone'), findsNothing);
  });
}
