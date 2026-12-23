import 'package:agent_console/core/protocol/models.dart';
import 'package:agent_console/features/chat/chat_notifier.dart';
import 'package:agent_console/features/chat/composer.dart';
import 'package:agent_console/features/chat/slash_commands.dart';
import 'package:agent_console/features/sessions/sessions_notifier.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

import 'support/fake_ws.dart';
import 'support/harness.dart';

void main() {
  Map<String, Object?> row(String tool, {String control = 'job'}) => sessionJson('s', control: control)..['tool'] = tool;

  group('the send box of a Notchling Agent session', () {
    Future<void> pump(WidgetTester tester, Session session) async {
      final TextEditingController controller = TextEditingController();
      addTearDown(controller.dispose);
      await tester.pumpWidget(host(Composer(
        controller: controller,
        send: const SendIdle(),
        viewOnly: !session.canMessage,
        onSend: () {},
        onRetry: () {},
        onDismissError: () {},
      )));
    }

    testWidgets('is there when the Mac can reply to it', (WidgetTester tester) async {
      await pump(tester, Session.fromJson(row('notchling')));
      expect(find.byType(TextField), findsOneWidget);
      expect(find.byType(SendDisc), findsOneWidget);
    });

    testWidgets('is not there when the Mac sends it as view only', (WidgetTester tester) async {
      await pump(tester, Session.fromJson(row('notchling', control: 'viewOnly')));
      expect(find.byType(TextField), findsNothing);
      expect(find.byType(SendDisc), findsNothing);
    });
  });

  group('the slash list', () {
    const Map<String, Object?> none = <String, Object?>{'commands': <Object?>[]};
    const Map<String, Object?> fromMac = <String, Object?>{
      'commands': <Object?>[
        <String, Object?>{'name': 'review', 'description': 'Review'},
        <String, Object?>{'name': 'ship', 'description': 'Ship it'},
      ],
    };

    Future<(ProviderContainer, FakeWs)> open(List<Map<String, Object?>> sessions, Map<String, Object?> commands) async {
      final FakeWs socket = happyMac(auto: <String, Map<String, Object?>>{
        'sessions.list': <String, Object?>{'sessions': sessions},
        'subscribe': <String, Object?>{'subscribed': true},
        'commands.list': commands,
      });
      final ProviderContainer container = containerWith(socket);
      await connect(container);
      container.listen<List<SlashCommand>>(slashCommandsProvider('s'), (List<SlashCommand>? a, List<SlashCommand> b) {});
      return (container, socket);
    }

    List<String> names(ProviderContainer container) =>
        <String>[for (final SlashCommand c in container.read(slashCommandsProvider('s'))) c.name];

    bool known(ProviderContainer container) => container.read(sessionsProvider).byId('s') != null;

    final List<String> builtIn = <String>[for (final SlashCommand c in builtInSlashCommands) c.name];

    test('is the built-in one for a Claude session', () async {
      final (ProviderContainer container, _) = await open(<Map<String, Object?>>[row('claude')], none);
      await until(() => known(container));
      expect(names(container), builtIn);
    });

    test('is the built-in one while the tool is not known', () async {
      final (ProviderContainer container, FakeWs socket) = await open(<Map<String, Object?>>[], none);
      await until(() => socket.sent.any((Map<String, Object?> m) => m['op'] == 'sessions.list'));
      await Future<void>.delayed(const Duration(milliseconds: 30));
      expect(names(container), builtIn);
    });

    for (final String tool in <String>['codex', 'agy', 'notchling']) {
      test('is empty for a $tool session', () async {
        final (ProviderContainer container, _) = await open(<Map<String, Object?>>[row(tool)], none);
        await until(() => known(container));
        await Future<void>.delayed(const Duration(milliseconds: 30));
        expect(names(container), isEmpty);
      });
    }

    for (final String tool in <String>['claude', 'codex', 'agy', 'notchling']) {
      test('is the Mac\'s own for a $tool session when the Mac sends one', () async {
        final (ProviderContainer container, _) = await open(<Map<String, Object?>>[row(tool)], fromMac);
        await until(() => known(container));
        await until(() => names(container).join(',') == 'review,ship');
        await Future<void>.delayed(const Duration(milliseconds: 30));
        expect(names(container), <String>['review', 'ship']);
      });
    }

    test('follows the tool when the session\'s row arrives later', () async {
      final (ProviderContainer container, FakeWs socket) = await open(<Map<String, Object?>>[], none);
      await until(() => socket.sent.any((Map<String, Object?> m) => m['op'] == 'sessions.list'));
      await Future<void>.delayed(const Duration(milliseconds: 30));
      expect(names(container), builtIn);
      socket.event('sessions', <String, Object?>{'data': <Object?>[row('notchling')]});
      await until(() => known(container));
      await until(() => names(container).isEmpty);
    });
  });
}
