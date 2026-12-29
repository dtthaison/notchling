import 'dart:convert';
import 'dart:io';

import 'package:agent_console/features/chat/chat_notifier.dart';
import 'package:agent_console/features/chat/chat_screen.dart';
import 'package:agent_console/features/chat/composer.dart';
import 'package:agent_console/features/chat/slash_commands.dart';
import 'package:agent_console/features/sessions/sessions_notifier.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

import 'support/fake_ws.dart';
import 'support/harness.dart';

void main() {
  Map<String, Object?> row(String id, String tool) => sessionJson(id, control: 'job')..['tool'] = tool;

  group('shared command word cases', () {
    test('matches the Mac rule for every case in the table', () {
      final File file = File('../../crates/transcript/tests/fixtures/slash-word-cases.json');
      expect(file.existsSync(), isTrue);
      final Map<String, Object?> table = (jsonDecode(file.readAsStringSync()) as Map<Object?, Object?>).cast<String, Object?>();
      final List<Object?> names = table['commands']! as List<Object?>;
      final SlashCatalog catalog = SlashCatalog(
        complete: true,
        commands: <SlashCommand>[
          for (final Object? name in names)
            SlashCommand(
              name: name! as String,
              description: '',
              route: 'message',
              source: 'built_in',
              available: true,
            ),
        ],
      );
      final List<Object?> cases = table['cases']! as List<Object?>;
      for (final Object? raw in cases) {
        final Map<String, Object?> entry = (raw! as Map<Object?, Object?>).cast<String, Object?>();
        final String text = entry['text']! as String;
        final String? wantWord = entry['word'] as String?;
        final String? wantUnknown = entry['unknown'] as String?;
        expect(slashCommandWord(text), wantWord, reason: 'slashCommandWord($text)');
        final SlashHold? hold = slashHoldFor(text, catalog);
        if (wantUnknown == null) {
          expect(hold, isNull, reason: 'slashHoldFor($text)');
        } else {
          expect(hold?.kind, SlashHoldKind.unknown, reason: 'slashHoldFor($text)');
          expect(hold?.command, '/$wantUnknown', reason: 'slashHoldFor($text)');
        }
      }
    });
  });

  group('slashCatalogProvider refresh', () {
    test('reloads after connect and throttles repeated calls while keeping one request in flight', () async {
      int asks = 0;
      final FakeWs socket = FakeWs(onSend: (FakeWs ws, Map<String, Object?> msg) {
        final String op = msg['op']! as String;
        if (op == 'hello') {
          ws.reply(msg['id']!, data: <String, Object?>{'version': 1});
        } else if (op == 'sessions.list') {
          ws.reply(msg['id']!, data: <String, Object?>{'sessions': <Object?>[row('s', 'agy')]});
        } else if (op == 'subscribe') {
          ws.reply(msg['id']!, data: <String, Object?>{'subscribed': true});
        } else if (op == 'commands.list') {
          asks++;
          if (asks == 1) {
            ws.reply(msg['id']!, data: <String, Object?>{'commands': <Object?>[], 'reason': 'not_loaded'});
          } else {
            ws.reply(msg['id']!, data: <String, Object?>{
              'complete': true,
              'commands': <Object?>[
                <String, Object?>{
                  'name': 'ship',
                  'description': 'Ship it',
                  'route': 'message',
                  'source': 'session',
                  'available': true,
                },
              ],
            });
          }
        }
      });
      final ProviderContainer container = containerWith(socket);
      await connect(container);
      container.listen<SlashCatalog>(slashCatalogProvider('s'), (SlashCatalog? a, SlashCatalog b) {});
      await until(() => container.read(slashCatalogProvider('s')).reason == 'not_loaded');
      expect(asks, 1);

      await container.read(slashCatalogProvider('s').notifier).refresh();
      expect(asks, 1);

      await container.read(slashCatalogProvider('s').notifier).refresh(force: true);
      expect(asks, 2);
      expect(container.read(slashCatalogProvider('s')).commands.single.name, 'ship');
      expect(container.read(slashCatalogProvider('s')).reason, isNull);
    });

    test('refreshForHold returns cleanly when the Mac is slow', () async {
      final List<Object> pendingIds = <Object>[];
      final FakeWs socket = FakeWs(onSend: (FakeWs ws, Map<String, Object?> msg) {
        final String op = msg['op']! as String;
        if (op == 'hello') {
          ws.reply(msg['id']!, data: <String, Object?>{'version': 1});
        } else if (op == 'sessions.list') {
          ws.reply(msg['id']!, data: <String, Object?>{'sessions': <Object?>[row('s', 'agy')]});
        } else if (op == 'subscribe') {
          ws.reply(msg['id']!, data: <String, Object?>{'subscribed': true});
        } else if (op == 'commands.list') {
          pendingIds.add(msg['id']!);
        }
      });
      final ProviderContainer container = containerWith(socket);
      await connect(container);
      container.listen<SlashCatalog>(slashCatalogProvider('s'), (SlashCatalog? a, SlashCatalog b) {});
      await until(() => pendingIds.length == 1);
      await container
          .read(slashCatalogProvider('s').notifier)
          .refreshForHold(timeout: const Duration(milliseconds: 30));
      expect(pendingIds.length, 1);
      socket.reply(pendingIds.first, data: <String, Object?>{'commands': <Object?>[], 'reason': 'not_loaded'});
    });

    test('drops a stale response from an earlier load after invalidation', () async {
      final List<Object> pendingIds = <Object>[];
      final FakeWs socket = FakeWs(onSend: (FakeWs ws, Map<String, Object?> msg) {
        final String op = msg['op']! as String;
        if (op == 'hello') {
          ws.reply(msg['id']!, data: <String, Object?>{'version': 1});
        } else if (op == 'sessions.list') {
          ws.reply(msg['id']!, data: <String, Object?>{'sessions': <Object?>[row('s', 'agy')]});
        } else if (op == 'subscribe') {
          ws.reply(msg['id']!, data: <String, Object?>{'subscribed': true});
        } else if (op == 'commands.list') {
          pendingIds.add(msg['id']!);
        }
      });
      final ProviderContainer container = containerWith(socket);
      await connect(container);
      container.listen<SlashCatalog>(slashCatalogProvider('s'), (SlashCatalog? a, SlashCatalog b) {});
      await until(() => pendingIds.length == 1);

      container.invalidate(slashCatalogProvider('s'));
      await until(() => pendingIds.length == 2);

      socket.reply(pendingIds[1], data: <String, Object?>{
        'complete': true,
        'commands': <Object?>[
          <String, Object?>{'name': 'fresh', 'description': 'Fresh', 'route': 'message', 'available': true},
        ],
      });
      await until(() => container.read(slashCatalogProvider('s')).commands.any((SlashCommand c) => c.name == 'fresh'));

      socket.reply(pendingIds[0], data: <String, Object?>{
        'complete': true,
        'commands': <Object?>[
          <String, Object?>{'name': 'stale', 'description': 'Stale', 'route': 'message', 'available': true},
        ],
      });
      await Future<void>.delayed(const Duration(milliseconds: 20));
      expect(container.read(slashCatalogProvider('s')).commands.single.name, 'fresh');
    });
  });

  group('composer slash interactions', () {
    testWidgets('tapping a command with routeWithValue message inserts trailing space without hold notice', (WidgetTester tester) async {
      final TextEditingController controller = TextEditingController(text: '/');
      addTearDown(controller.dispose);
      SlashHold? held;
      int dismissed = 0;
      await tester.pumpWidget(host(Composer(
        controller: controller,
        send: const SendIdle(),
        viewOnly: false,
        onSend: () {},
        onRetry: () {},
        onDismissError: () {},
        onSlashHold: (SlashHold h) => held = h,
        onDismissSlashHold: () => dismissed++,
        commands: const <SlashCommand>[
          SlashCommand(
            name: 'model',
            description: 'Change model',
            route: 'terminal',
            routeWithValue: 'message',
            available: true,
          ),
        ],
      )));
      await tester.pumpAndSettle();
      await tester.tap(find.text('/model'));
      await tester.pump();
      expect(controller.text, '/model ');
      expect(held, isNull);
      expect(dismissed, 1);
    });

    testWidgets('hold notice is a live region and hides once text changes', (WidgetTester tester) async {
      final TextEditingController controller = TextEditingController(text: '/model');
      addTearDown(controller.dispose);
      await tester.pumpWidget(host(Composer(
        controller: controller,
        send: const SendIdle(),
        viewOnly: false,
        onSend: () {},
        onRetry: () {},
        onDismissError: () {},
        slashHold: const SlashHold(SlashHoldKind.terminal, '/model'),
        commands: const <SlashCommand>[],
      )));
      await tester.pumpAndSettle();
      final Finder notice = find.text("/model opens in the terminal on your Mac, so it wasn't sent.");
      expect(notice, findsOneWidget);
      final Semantics live = tester.widget<Semantics>(
        find.ancestor(of: notice, matching: find.byWidgetPredicate((Widget w) => w is Semantics && w.properties.liveRegion == true)).first,
      );
      expect(live.properties.liveRegion, isTrue);

      controller.text = '/model opus';
      await tester.pump();
      expect(notice, findsNothing);
    });

    testWidgets('long command name with badge does not overflow on narrow width and large text scale', (WidgetTester tester) async {
      final TextEditingController controller = TextEditingController(text: '/');
      addTearDown(controller.dispose);
      await tester.pumpWidget(host(
        SizedBox(
          width: 240,
          child: Composer(
            controller: controller,
            send: const SendIdle(),
            viewOnly: false,
            onSend: () {},
            onRetry: () {},
            onDismissError: () {},
            commands: const <SlashCommand>[
              SlashCommand(
                name: 'very-long-command-name-that-wraps-or-shortens',
                description: 'A long description for a narrow screen',
                route: 'terminal',
                available: false,
              ),
            ],
          ),
        ),
        textScale: 2.0,
      ));
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
    });
  });

  group('compact via session.command', () {
    test('canSendCompact accepts only available compact route', () {
      const SlashCatalog agent = SlashCatalog(
        complete: true,
        commands: <SlashCommand>[
          SlashCommand(name: 'compact', description: 'Compact', route: 'compact', source: 'built_in', available: true),
          SlashCommand(name: 'mode', description: 'Mode', route: 'option', source: 'built_in', available: true),
        ],
      );
      const SlashCatalog off = SlashCatalog(
        complete: true,
        commands: <SlashCommand>[
          SlashCommand(name: 'compact', description: 'Compact', route: 'compact', source: 'built_in', available: false),
        ],
      );
      const SlashCatalog codex = SlashCatalog(
        complete: true,
        commands: <SlashCommand>[
          SlashCommand(name: 'review', description: 'Review', route: 'terminal', source: 'built_in', available: true),
        ],
      );
      expect(canSendCompact('/compact', agent), isTrue);
      expect(canSendCompact('/compact keep tests', agent), isTrue);
      expect(canSendCompact('/mode plan', agent), isFalse);
      expect(canSendCompact('/compact', off), isFalse);
      expect(canSendCompact('/compact', codex), isFalse);
      expect(canSendCompact('/Users/x/a.png', agent), isFalse);
    });

    test('runCompact sends session.command and falls back to unsupported on older Mac', () async {
      bool refuse = false;
      final List<Map<String, Object?>> commands = <Map<String, Object?>>[];
      final FakeWs socket = FakeWs(onSend: (FakeWs ws, Map<String, Object?> msg) {
        final String op = msg['op']! as String;
        if (op == 'hello') {
          ws.reply(msg['id']!, data: <String, Object?>{'version': 1});
        } else if (op == 'sessions.list') {
          ws.reply(msg['id']!, data: <String, Object?>{'sessions': <Object?>[row('s', 'notchling')]});
        } else if (op == 'subscribe') {
          ws.reply(msg['id']!, data: <String, Object?>{'subscribed': true});
        } else if (op == 'chat.get') {
          ws.reply(msg['id']!, data: <String, Object?>{'messages': <Object?>[], 'hasMore': false});
        } else if (op == 'session.command') {
          commands.add(msg);
          if (refuse) {
            ws.fail(msg['id']!, 'invalid', 'No such op "session.command".');
          } else {
            ws.reply(msg['id']!, data: <String, Object?>{'sent': true});
          }
        }
      });
      final ProviderContainer container = containerWith(socket);
      await connect(container);
      await until(() => container.read(sessionsProvider).byId('s') != null);
      final ChatNotifier notifier = container.read(chatProvider('s').notifier);

      expect(await notifier.runCompact('/compact', key: 'k1'), CompactResult.sent);
      expect(commands.single['sessionId'], 's');
      expect(commands.single['command'], '/compact');
      expect(commands.single['key'], 'k1');

      refuse = true;
      expect(await notifier.runCompact('/compact', key: 'k2'), CompactResult.unsupported);
    });

    testWidgets('Retry of a failed compact leaves the message typed meanwhile in the box', (WidgetTester tester) async {
      String? code = 'busy';
      final List<Object?> sent = <Object?>[];
      final FakeWs socket = FakeWs(onSend: (FakeWs ws, Map<String, Object?> msg) {
        final String op = msg['op']! as String;
        if (op == 'hello') {
          ws.reply(msg['id']!, data: <String, Object?>{'version': 1});
        } else if (op == 'sessions.list') {
          ws.reply(msg['id']!, data: <String, Object?>{'sessions': <Object?>[row('s', 'notchling')]});
        } else if (op == 'subscribe') {
          ws.reply(msg['id']!, data: <String, Object?>{'subscribed': true});
        } else if (op == 'chat.get') {
          ws.reply(msg['id']!, data: <String, Object?>{'messages': <Object?>[], 'hasMore': false});
        } else if (op == 'commands.list') {
          ws.reply(msg['id']!, data: <String, Object?>{
            'complete': true,
            'commands': <Object?>[
              <String, Object?>{'name': 'compact', 'description': 'Compact', 'route': 'compact', 'available': true},
            ],
          });
        } else if (op == 'session.command') {
          sent.add(msg['command']);
          if (code != null) {
            ws.fail(msg['id']!, code, 'Not now.');
          } else {
            ws.reply(msg['id']!, data: <String, Object?>{'sent': true});
          }
        }
      });
      final ProviderContainer container = containerWith(socket);
      await tester.runAsync(() async {
        await connect(container);
        await until(() => container.read(sessionsProvider).byId('s') != null);
        container.listen<SlashCatalog>(slashCatalogProvider('s'), (SlashCatalog? a, SlashCatalog b) {});
        await until(() => container.read(slashCatalogProvider('s')).complete == true);
      });
      container.read(selectedSessionIdProvider.notifier).select('s');
      await tester.pumpWidget(UncontrolledProviderScope(
        container: container,
        child: host(const Scaffold(body: ChatScreen()), screen: true),
      ));
      await tester.pump(const Duration(milliseconds: 100));
      Composer box() => tester.widget<Composer>(find.byType(Composer));

      box().controller.text = '/compact';
      box().onSend();
      await tester.runAsync(() => until(() => container.read(chatProvider('s')).send is SendFailed));
      await tester.pump();

      box().controller.text = 'my next message';
      code = null;
      box().onRetry();
      await tester.runAsync(() => until(() => container.read(chatProvider('s')).send is SendIdle));
      await tester.pump();
      expect(sent, <Object?>['/compact', '/compact']);
      expect(box().controller.text, 'my next message');
      await tester.pumpWidget(const SizedBox());
      await tester.pump(const Duration(seconds: 1));
    });

    test('a compact with no clear answer keeps its key, and the next one after a success gets its own', () async {
      String? code = 'busy';
      final List<Object?> keys = <Object?>[];
      final FakeWs socket = FakeWs(onSend: (FakeWs ws, Map<String, Object?> msg) {
        final String op = msg['op']! as String;
        if (op == 'hello') {
          ws.reply(msg['id']!, data: <String, Object?>{'version': 1});
        } else if (op == 'sessions.list') {
          ws.reply(msg['id']!, data: <String, Object?>{'sessions': <Object?>[row('s', 'notchling')]});
        } else if (op == 'subscribe') {
          ws.reply(msg['id']!, data: <String, Object?>{'subscribed': true});
        } else if (op == 'chat.get') {
          ws.reply(msg['id']!, data: <String, Object?>{'messages': <Object?>[], 'hasMore': false});
        } else if (op == 'session.command') {
          keys.add(msg['key']);
          if (code != null) {
            ws.fail(msg['id']!, code, 'Not now.');
          } else {
            ws.reply(msg['id']!, data: <String, Object?>{'sent': true});
          }
        }
      });
      final ProviderContainer container = containerWith(socket);
      await connect(container);
      await until(() => container.read(sessionsProvider).byId('s') != null);
      final ChatNotifier notifier = container.read(chatProvider('s').notifier);

      expect(await notifier.runCompact('/compact'), CompactResult.failed);
      code = null;
      expect(await notifier.runCompact('/compact'), CompactResult.sent);
      expect(keys[0], isNotNull);
      expect(keys[1], keys[0]);

      expect(await notifier.runCompact('/compact'), CompactResult.sent);
      expect(keys[2], isNot(keys[0]));

      code = 'invalid';
      expect(await notifier.runCompact('/compact'), CompactResult.failed);
      expect(await notifier.runCompact('/compact'), CompactResult.failed);
      expect(keys[4], isNot(keys[3]));
    });
  });
}
