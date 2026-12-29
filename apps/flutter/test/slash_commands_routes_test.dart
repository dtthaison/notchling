import 'package:agent_console/features/chat/chat_notifier.dart';
import 'package:agent_console/features/chat/composer.dart';
import 'package:agent_console/features/chat/slash_commands.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

import 'support/fake_ws.dart';
import 'support/harness.dart';

void main() {
  Map<String, Object?> row(String tool) => sessionJson('s', control: 'job')..['tool'] = tool;

  group('slashHoldFor', () {
    const SlashCatalog fullCodex = SlashCatalog(
      complete: true,
      commands: <SlashCommand>[
        SlashCommand(name: 'review', description: 'Review', route: 'terminal', source: 'built_in', available: true),
        SlashCommand(name: 'model', description: 'Model', route: 'app', source: 'built_in', available: true),
      ],
    );

    const SlashCatalog fullAgent = SlashCatalog(
      complete: true,
      commands: <SlashCommand>[
        SlashCommand(name: 'compact', description: 'Compact', route: 'compact', source: 'built_in', available: true),
        SlashCommand(name: 'mode', description: 'Mode', route: 'option', source: 'built_in', available: true),
        SlashCommand(name: 'todos', description: 'Todos', route: 'terminal', source: 'built_in', available: true),
      ],
    );

    const SlashCatalog partialClaude = SlashCatalog(
      complete: false,
      commands: <SlashCommand>[
        SlashCommand(name: 'compact', description: 'Compact', route: 'message', source: 'built_in', available: true),
        SlashCommand(name: 'model', description: 'Model', route: 'terminal', routeWithValue: 'message', source: 'built_in', available: true),
        SlashCommand(name: 'plugin', description: 'Plugin', route: 'terminal', source: 'built_in', available: true),
      ],
    );

    test('holds terminal, app, compact, option and unavailable commands', () {
      expect(slashHoldFor('/review', fullCodex)?.kind, SlashHoldKind.terminal);
      expect(slashHoldFor('/model', fullCodex)?.kind, SlashHoldKind.macApp);
      expect(slashHoldFor('/compact', fullAgent)?.kind, SlashHoldKind.compactUnsupported);
      expect(slashHoldFor('/mode plan', fullAgent)?.kind, SlashHoldKind.optionOnMac);
      const SlashCatalog off = SlashCatalog(
        complete: true,
        commands: <SlashCommand>[
          SlashCommand(name: 'compact', description: 'Compact', route: 'compact', source: 'built_in', available: false),
        ],
      );
      expect(slashHoldFor('/compact', off)?.kind, SlashHoldKind.unavailable);
    });

    test('lets message and routeWithValue message through', () {
      expect(slashHoldFor('/compact', partialClaude), isNull);
      expect(slashHoldFor('/model opus', partialClaude), isNull);
      expect(slashHoldFor('/model', partialClaude)?.kind, SlashHoldKind.terminal);
      expect(slashHoldFor('hello', fullCodex), isNull);
    });

    test('holds an unknown word only when the Mac gave a full list', () {
      expect(slashHoldFor('/nope', fullCodex)?.kind, SlashHoldKind.unknown);
      expect(slashHoldFor('/nope', partialClaude), isNull);
      expect(slashHoldFor('/nope', const SlashCatalog(commands: <SlashCommand>[], reason: 'not_loaded')), isNull);
    });

    test('behaves as today with an older Mac or empty list', () {
      const SlashCatalog olderMac = SlashCatalog(
        commands: <SlashCommand>[
          SlashCommand(name: 'review', description: 'Review'),
          SlashCommand(name: 'compact', description: 'Compact'),
        ],
      );
      expect(slashHoldFor('/review', olderMac), isNull);
      expect(slashHoldFor('/unknown', olderMac), isNull);
      expect(slashHoldFor('/review', const SlashCatalog()), isNull);
    });
  });

  group('slashCatalogProvider', () {
    for (final String tool in <String>['claude', 'codex', 'agy', 'notchling']) {
      test('loads route, source, available and complete for $tool', () async {
        final FakeWs socket = happyMac(auto: <String, Map<String, Object?>>{
          'sessions.list': <String, Object?>{'sessions': <Object?>[row(tool)]},
          'subscribe': <String, Object?>{'subscribed': true},
          'commands.list': <String, Object?>{
            'complete': tool != 'claude',
            'commands': <Object?>[
              <String, Object?>{
                'name': 'review',
                'description': 'Review',
                'route': tool == 'codex' ? 'terminal' : 'message',
                'source': 'built_in',
                'available': tool != 'notchling',
              },
            ],
          },
        });
        final ProviderContainer container = containerWith(socket);
        await connect(container);
        container.listen<SlashCatalog>(slashCatalogProvider('s'), (SlashCatalog? a, SlashCatalog b) {});
        await until(() => container.read(slashCatalogProvider('s')).hasRoutes);
        final SlashCatalog catalog = container.read(slashCatalogProvider('s'));
        expect(catalog.complete, tool != 'claude');
        expect(catalog.commands.single.route, tool == 'codex' ? 'terminal' : 'message');
        expect(catalog.commands.single.available, tool != 'notchling');
      });
    }

    test('keeps not_loaded reason when the Mac has no commands yet', () async {
      final FakeWs socket = happyMac(auto: <String, Map<String, Object?>>{
        'sessions.list': <String, Object?>{'sessions': <Object?>[row('agy')]},
        'subscribe': <String, Object?>{'subscribed': true},
        'commands.list': <String, Object?>{'commands': <Object?>[], 'reason': 'not_loaded'},
      });
      final ProviderContainer container = containerWith(socket);
      await connect(container);
      container.listen<SlashCatalog>(slashCatalogProvider('s'), (SlashCatalog? a, SlashCatalog b) {});
      await until(() => container.read(slashCatalogProvider('s')).reason == 'not_loaded');
      expect(container.read(slashCatalogProvider('s')).commands, isEmpty);
    });
  });

  group('composer slash rows', () {
    testWidgets('terminal and unavailable rows show words and picking keeps text without sending', (WidgetTester tester) async {
      final TextEditingController controller = TextEditingController(text: '/');
      addTearDown(controller.dispose);
      int sends = 0;
      SlashHold? held;
      await tester.pumpWidget(host(Composer(
        controller: controller,
        send: const SendIdle(),
        viewOnly: false,
        onSend: () => sends++,
        onRetry: () {},
        onDismissError: () {},
        onSlashHold: (SlashHold h) => held = h,
        commands: const <SlashCommand>[
          SlashCommand(name: 'review', description: 'Review diff', route: 'terminal', available: true),
          SlashCommand(name: 'compact', description: 'Summarize', route: 'compact', available: false),
          SlashCommand(name: 'model', description: 'Pick model', route: 'app', available: true),
        ],
      )));
      await tester.pumpAndSettle();
      expect(find.text('Terminal'), findsOneWidget);
      expect(find.text('Unavailable'), findsOneWidget);
      expect(find.text('Mac app'), findsOneWidget);
      final Opacity dimmed = tester.widget<Opacity>(
        find.ancestor(of: find.text('/compact'), matching: find.byType(Opacity)).first,
      );
      expect(dimmed.opacity, lessThan(1.0));

      await tester.tap(find.text('/review'));
      await tester.pump();
      expect(sends, 0);
      expect(controller.text, '/review');
      expect(held?.kind, SlashHoldKind.terminal);
    });

    testWidgets('not_loaded reason shows a notice when typing /', (WidgetTester tester) async {
      final TextEditingController controller = TextEditingController(text: '/');
      addTearDown(controller.dispose);
      await tester.pumpWidget(host(Composer(
        controller: controller,
        send: const SendIdle(),
        viewOnly: false,
        onSend: () {},
        onRetry: () {},
        onDismissError: () {},
        commands: const <SlashCommand>[],
        slashReason: 'not_loaded',
      )));
      await tester.pumpAndSettle();
      expect(find.text('Commands appear once this session is open.'), findsOneWidget);
    });
  });
}
