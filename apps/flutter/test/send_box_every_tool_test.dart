import 'package:agent_console/core/protocol/models.dart';
import 'package:agent_console/features/chat/chat_screen.dart';
import 'package:agent_console/features/chat/composer.dart';
import 'package:agent_console/features/sessions/sessions_notifier.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:flutter_test/flutter_test.dart';

import 'support/harness.dart';

Session _session(String tool, SessionControl control) => Session(
  id: 's1',
  name: 'Session 1',
  project: 'app',
  cwd: '/tmp/app',
  entrypoint: 'cli',
  state: SessionState.running,
  control: control,
  lastActivity: DateTime(2026, 12, 16),
  subagents: const <Subagent>[],
  tool: tool,
);

class _Sessions extends SessionsNotifier {
  _Sessions(this.session);
  final Session session;
  @override
  SessionsState build() =>
      SessionsState(phase: LoadPhase.ready, sessions: <Session>[session]);
}

Future<Composer> _composer(WidgetTester tester, Session session) async {
  final ProviderContainer container = ProviderContainer(
    overrides: <Override>[
      sessionsProvider.overrideWith(() => _Sessions(session)),
    ],
  );
  addTearDown(container.dispose);
  container.read(selectedSessionIdProvider.notifier).select('s1');
  await tester.pumpWidget(
    UncontrolledProviderScope(
      container: container,
      child: host(const Scaffold(body: ChatScreen()), screen: true),
    ),
  );
  await tester.pump(const Duration(milliseconds: 50));
  return tester.widget<Composer>(find.byType(Composer));
}

void main() {
  for (final String tool in <String>['claude', 'codex', 'agy', 'notchling']) {
    testWidgets('a $tool session the Mac lets us message has a send box', (
      WidgetTester tester,
    ) async {
      final Composer composer = await _composer(
        tester,
        _session(tool, SessionControl.console),
      );
      expect(composer.onSendText, isNotNull);
    });
  }

  testWidgets('a view-only Codex session has no send box', (
    WidgetTester tester,
  ) async {
    final Composer composer = await _composer(
      tester,
      _session('codex', SessionControl.viewOnly),
    );
    expect(composer.onSendText, isNull);
  });
}
