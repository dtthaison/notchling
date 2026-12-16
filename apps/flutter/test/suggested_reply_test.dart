import 'package:agent_console/core/protocol/models.dart';
import 'package:agent_console/features/chat/composer.dart';
import 'package:agent_console/features/chat/chat_notifier.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'support/fake_ws.dart';
import 'support/harness.dart';

void main() {
  test('Session.suggestedReply is read when the Mac sends it and null from an older Mac', () {
    final Map<String, Object?> sent = sessionJson('a')..['suggestedReply'] = 'send me the steps';
    expect(Session.fromJson(sent).suggestedReply, 'send me the steps');
    expect(Session.fromJson(sessionJson('b')).suggestedReply, isNull);
  });

  group('Composer suggestion', () {
    Future<TextEditingController> pump(WidgetTester tester, {String? suggestion, String text = '', VoidCallback? onSend}) async {
      final TextEditingController controller = TextEditingController(text: text);
      addTearDown(controller.dispose);
      await tester.pumpWidget(host(Composer(
        controller: controller,
        send: const SendIdle(),
        viewOnly: false,
        onSend: onSend ?? () {},
        onRetry: () {},
        onDismissError: () {},
        suggestion: suggestion,
      )));
      return controller;
    }

    testWidgets('shows the suggestion as the hint and Use puts it in the box without sending', (WidgetTester tester) async {
      int sent = 0;
      final TextEditingController controller = await pump(tester, suggestion: 'send me the steps', onSend: () => sent++);
      expect(find.text('send me the steps'), findsOneWidget);
      expect(find.text('Message this session'), findsNothing);
      await tester.tap(find.text('Use'));
      await tester.pump();
      expect(controller.text, 'send me the steps');
      expect(sent, 0);
    });

    testWidgets('a suggestion, even a long one, never makes the box taller', (WidgetTester tester) async {
      await pump(tester);
      final Size plain = tester.getSize(find.byType(TextField));
      await pump(tester, suggestion: 'send me the steps');
      expect(tester.getSize(find.byType(TextField)), plain);
      await pump(tester, suggestion: 'send me the steps to create the app and then run every check ' * 6);
      expect(tester.getSize(find.byType(TextField)), plain);
      expect(find.text('Use'), findsOneWidget);
    });

    testWidgets('typing hides it and no suggestion keeps the usual hint', (WidgetTester tester) async {
      await pump(tester, suggestion: 'send me the steps', text: 'hello');
      expect(find.text('Use'), findsNothing);
      await pump(tester);
      expect(find.text('Message this session'), findsOneWidget);
      expect(find.text('Use'), findsNothing);
    });
  });
}
