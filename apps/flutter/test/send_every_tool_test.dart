import 'package:agent_console/core/protocol/models.dart';
import 'package:agent_console/features/chat/chat_notifier.dart';
import 'package:agent_console/features/chat/composer.dart';
import 'package:agent_console/features/chat/composer_controls.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'support/fake_ws.dart';
import 'support/harness.dart';

void main() {
  Session session(String id, {required String tool, required String control}) =>
      Session.fromJson(sessionJson(id, control: control)..['tool'] = tool);

  test('a Codex or Antigravity session the Mac can reply to can be messaged', () {
    expect(session('codex:a', tool: 'codex', control: 'job').canMessage, isTrue);
    expect(session('agy:a', tool: 'agy', control: 'job').canMessage, isTrue);
    expect(session('c', tool: 'claude', control: 'console').canMessage, isTrue);
  });

  test('a Notchling Agent session the Mac sends as view only cannot', () {
    expect(session('notchling:a', tool: 'notchling', control: 'viewOnly').canMessage, isFalse);
  });

  Future<void> pump(WidgetTester tester, {required bool viewOnly, void Function(String text)? onSendText}) async {
    final TextEditingController controller = TextEditingController();
    addTearDown(controller.dispose);
    await tester.pumpWidget(host(Composer(
      controller: controller,
      send: const SendIdle(),
      viewOnly: viewOnly,
      onSend: () {},
      onRetry: () {},
      onDismissError: () {},
      onSendText: onSendText,
    )));
  }

  testWidgets('a Codex session with canMessage shows the send box without the Claude-only chips', (WidgetTester tester) async {
    final Session codex = session('codex:a', tool: 'codex', control: 'job');
    await pump(tester, viewOnly: !codex.canMessage);
    expect(find.byType(TextField), findsOneWidget);
    expect(find.text('Message this session'), findsOneWidget);
    expect(find.byType(SendDisc), findsOneWidget);
    expect(find.byType(ComposerControls), findsNothing);
    expect(find.textContaining('view only'), findsNothing);
  });

  testWidgets('a view-only session shows why instead of the send box', (WidgetTester tester) async {
    final Session agent = session('notchling:a', tool: 'notchling', control: 'viewOnly');
    await pump(tester, viewOnly: !agent.canMessage);
    expect(find.byType(TextField), findsNothing);
    expect(find.textContaining('view only'), findsOneWidget);
  });
}
