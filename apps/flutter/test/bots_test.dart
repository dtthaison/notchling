import 'dart:convert';
import 'dart:io';

import 'package:agent_console/core/protocol/bots_models.dart';
import 'package:agent_console/core/protocol/generated.dart' as wire;
import 'package:agent_console/core/protocol/models.dart' show InboxItem;
import 'package:agent_console/features/inbox/inbox_screen.dart';
import 'package:agent_console/features/bots/bots_board_screen.dart';
import 'package:agent_console/features/bots/bots_notifier.dart';
import 'package:agent_console/features/bots/bots_room_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

import 'support/fake_ws.dart';
import 'support/harness.dart';

typedef Json = Map<String, Object?>;

Json fixture(String name) =>
    (jsonDecode(File('../../protocol/fixtures/$name.json').readAsStringSync())
            as Map<Object?, Object?>)
        .cast<String, Object?>();

Json dataOf(String name) =>
    (fixture(name)['data']! as Map<Object?, Object?>).cast<String, Object?>();

Json workItem(
  String id, {
  String state = 'queued',
  String? shown,
  bool held = false,
  String title = 'Fix the clock',
}) => <String, Object?>{
  'id': id,
  'title': title,
  'state': state,
  'shown': ?shown,
  'held': held,
};

void main() {
  group('parsing', () {
    test('the models read the board fixture as the generated types do', () {
      final Json data = dataOf('WorkListResponse');
      final List<BotItem> items = parseBotList(
        (data['items']! as List<Object?>),
        BotItem.fromJson,
      );
      final wire.WorkListResponseData generated =
          wire.WorkListResponseData.fromJson(data);
      expect(items.length, generated.items.length);
      final BotItem item = items.single;
      expect(item.id, generated.items.single.id);
      expect(item.title, 'Fix the notch clock');
      expect(item.group, 'building');
      expect(item.issue, '142');
      expect(item.tasksDone, 1);
      expect(item.tasksTotal, 3);
      expect(item.children.single.id, 'wi-13');
      expect(item.owner, 'builder');
      final BotsInfo info = BotsInfo.fromJson(data['bots']);
      expect(info.enabled, isTrue);
      expect(info.waiting, 1);
    });

    test('an empty board and a board with no bots object read as empty', () {
      final Json data = dataOf('WorkListResponse.empty');
      expect(parseBotList(data['items'], BotItem.fromJson), isEmpty);
      expect(BotsInfo.fromJson(data['bots']).waiting, isNull);
    });

    test('the room fixture reads tasks, log lines and notes', () {
      final BotRoom room = BotRoom.fromJson(dataOf('WorkGetResponse'));
      expect(room.item.id, 'wi-12');
      expect(room.tasks.map((BotTask t) => t.status), <String?>[
        'done',
        'doing',
      ]);
      expect(room.events.single.from, 'queued');
      expect(room.events.single.to, 'building');
      expect(room.notes.first.text, 'The clock drifts after sleep.');
      expect(room.notes.last.text, isNull);
      expect(room.notes.last.forBot, 'builder');
      expect(room.hasMore, isFalse);
    });

    test('the outputs fixture reads an output with no text', () {
      final List<BotOutput> outputs = parseBotList(
        dataOf('WorkOutputsResponse')['outputs'],
        BotOutput.fromJson,
      );
      expect(outputs.single.id, 'out-7');
      expect(outputs.single.kind, 'plan');
      expect(outputs.single.size, 1200);
    });

    test(
      'a field of the wrong type is read as missing and a broken entry is skipped',
      () {
        final List<BotItem> items = parseBotList(<Object?>[
          <String, Object?>{
            'id': 'a',
            'title': 5,
            'state': <Object?>[],
            'links': 'x',
            'tasks': 3,
            'children': 'no',
            'held': 'yes',
            'since': 'now',
          },
          <String, Object?>{'title': 'no id'},
          'junk',
          <String, Object?>{
            'id': 'b',
            'links': <String, Object?>{'issue': 12},
            'children': <Object?>[
              5,
              <String, Object?>{'id': 'c'},
            ],
          },
        ], BotItem.fromJson);
        expect(items.map((BotItem i) => i.id), <String>['a', 'b']);
        final BotItem a = items.first;
        expect(a.title, isNull);
        expect(a.label, 'a');
        expect(a.state, isNull);
        expect(a.group, 'queued');
        expect(a.issue, isNull);
        expect(a.tasksTotal, isNull);
        expect(a.children, isEmpty);
        expect(a.held, isFalse);
        expect(a.since, isNull);
        expect(items.last.issue, '12');
        expect(items.last.children.map((BotChild c) => c.id), <String>['c']);
      },
    );

    test(
      'a room without an item object is an error and a room of bare lists is empty',
      () {
        expect(
          () => BotRoom.fromJson(<String, Object?>{'tasks': <Object?>[]}),
          throwsFormatException,
        );
        final BotRoom bare = BotRoom.fromJson(<String, Object?>{
          'item': <String, Object?>{'id': 'x'},
          'tasks': 4,
          'events': null,
        });
        expect(bare.tasks, isEmpty);
        expect(bare.events, isEmpty);
        expect(bare.notes, isEmpty);
      },
    );

    test('the group comes from shown, else from the state', () {
      expect(
        BotItem.fromJson(workItem('a', state: 'waiting_for_you:issue')).group,
        'waiting_for_you',
      );
      expect(BotItem.fromJson(workItem('a', state: 'stuck')).group, 'blocked');
      expect(
        BotItem.fromJson(
          workItem('a', state: 'building', shown: 'review'),
        ).group,
        'review',
      );
      expect(
        BotItem.fromJson(workItem('a', state: 'odd', shown: 'odd')).group,
        'queued',
      );
    });
  });

  group('what each state allows', () {
    List<BotAction> actions(String state, {bool held = false}) =>
        BotItem.fromJson(workItem('a', state: state, held: held)).actions;

    test(
      'a proposal is approved or rejected',
      () => expect(actions('proposed'), <BotAction>[
        BotAction.approve,
        BotAction.reject,
      ]),
    );
    test('a running step is stopped or parked', () {
      expect(actions('building'), <BotAction>[BotAction.stop, BotAction.park]);
      expect(actions('review'), <BotAction>[BotAction.stop, BotAction.park]);
    });
    test(
      'a held step is retried or parked, never stopped',
      () => expect(actions('building', held: true), <BotAction>[
        BotAction.retry,
        BotAction.park,
      ]),
    );
    test(
      'a blocked item is retried, parked or rejected',
      () => expect(actions('blocked'), <BotAction>[
        BotAction.retry,
        BotAction.park,
        BotAction.reject,
      ]),
    );
    test(
      'a parked item is retried or rejected',
      () => expect(actions('parked'), <BotAction>[
        BotAction.retry,
        BotAction.reject,
      ]),
    );
    test('a plan waits for the Mac and can only be rejected here', () {
      final BotItem plan = BotItem.fromJson(
        workItem('a', state: 'waiting_for_you:plan'),
      );
      expect(plan.planWaiting, isTrue);
      expect(plan.actions, <BotAction>[BotAction.reject]);
    });
    test('a finished item has no action', () {
      expect(actions('done'), isEmpty);
      expect(actions('closed'), isEmpty);
    });
  });

  group('cards of the bots', () {
    InboxItem plan() => InboxItem.fromJson(<String, Object?>{
      'id': 'c1',
      'kind': 'plan',
      'title': 'Plan ready',
      'detail': '',
      'createdMs': 1,
      'state': 'open',
      'workItem': 'wi-12',
      'project': 'notchling',
      'actions': <Object?>[
        <String, Object?>{'id': 'open', 'label': 'Open', 'primary': true},
      ],
    });

    test(
      'the model reads the work item of a card and an older Mac sends none',
      () {
        expect(plan().workItem, 'wi-12');
        expect(
          InboxItem.fromJson(<String, Object?>{
            'id': 'x',
            'workItem': 4,
          }).workItem,
          isNull,
        );
        expect(
          InboxItem.fromJson(<String, Object?>{'id': 'x'}).workItem,
          isNull,
        );
      },
    );

    testWidgets('a plan card says open on the Mac and offers the item room', (
      WidgetTester tester,
    ) async {
      await tester.pumpWidget(
        ProviderScope(child: host(InboxCard(item: plan(), busy: false))),
      );
      expect(find.text('Open on Mac'), findsOneWidget);
      expect(find.text('Open Item'), findsOneWidget);
    });
  });

  group('the board', () {
    FakeWs mac({
      required bool bots,
      List<Json> items = const <Json>[],
      int? waiting,
      int failSteers = 0,
    }) {
      int refused = 0;
      return FakeWs(
        onSend: (FakeWs s, Json m) {
          switch (m['op']) {
            case 'hello':
              s.reply(m['id']!, data: <String, Object?>{'version': 1});
            case 'work.list':
              if (bots) {
                s.reply(
                  m['id']!,
                  data: <String, Object?>{
                    'items': items,
                    if (waiting != null)
                      'bots': <String, Object?>{
                        'enabled': true,
                        'waiting': waiting,
                      },
                  },
                );
              } else {
                s.fail(m['id']!, 'invalid', 'No such op "work.list".');
              }
            case 'work.get':
              s.reply(m['id']!, data: dataOf('WorkGetResponse'));
            case 'work.outputs':
              s.reply(m['id']!, data: dataOf('WorkOutputsResponse'));
            case 'work.steer':
              if (refused < failSteers) {
                refused++;
                s.fail(m['id']!, 'timeout');
              } else {
                s.reply(
                  m['id']!,
                  data: <String, Object?>{'noted': true, 'n': 3},
                );
              }
            case 'work.decide':
              if (m['action'] == 'park') {
                s.fail(m['id']!, 'invalid', 'A proposal cannot be parked.');
              } else {
                s.reply(m['id']!, data: <String, Object?>{'state': 'queued'});
              }
            default:
              s.reply(m['id']!, data: const <String, Object?>{});
          }
        },
      );
    }

    Future<ProviderContainer> open(WidgetTester tester, FakeWs socket) async {
      final ProviderContainer container = containerWith(socket);
      await tester.runAsync(() async {
        await connect(container);
        container.listen<BotsState>(
          botsBoardProvider,
          (BotsState? a, BotsState b) {},
        );
        await until(
          () => container.read(botsBoardProvider).phase != BotsPhase.loading,
        );
      });
      return container;
    }

    Widget app(ProviderContainer container, Widget child) =>
        UncontrolledProviderScope(
          container: container,
          child: host(child, screen: true),
        );

    testWidgets('the row is hidden when the Mac answers invalid', (
      WidgetTester tester,
    ) async {
      final ProviderContainer container = await open(tester, mac(bots: false));
      expect(container.read(botsBoardProvider).phase, BotsPhase.unsupported);
      await tester.pumpWidget(app(container, const Scaffold(body: BotsRow())));
      expect(find.text('Bots'), findsNothing);
      expect(find.byType(InkWell), findsNothing);
    });

    testWidgets(
      'the row shows the waiting count and opens the board by state',
      (WidgetTester tester) async {
        final ProviderContainer container = await open(
          tester,
          mac(
            bots: true,
            waiting: 2,
            items: <Json>[
              workItem('a', state: 'proposed', title: 'Add a test'),
              workItem('b', state: 'building', title: 'Fix the clock'),
            ],
          ),
        );
        expect(container.read(botsBoardProvider).phase, BotsPhase.ready);
        await tester.pumpWidget(
          app(container, const Scaffold(body: BotsRow())),
        );
        expect(find.text('Bots'), findsOneWidget);
        expect(find.text('2 items wait for you'), findsOneWidget);
        await tester.tap(find.text('Bots'));
        await tester.pumpAndSettle();
        expect(find.text('PROPOSED (1)'), findsOneWidget);
        expect(find.text('BUILDING (1)'), findsOneWidget);
        expect(find.text('Add a test'), findsOneWidget);
      },
    );

    testWidgets(
      'the room shows a note box and only the buttons its state allows',
      (WidgetTester tester) async {
        final FakeWs socket = mac(bots: true);
        final ProviderContainer container = await open(tester, socket);
        await tester.pumpWidget(
          app(container, const BotsRoomScreen(itemId: 'wi-12')),
        );
        await tester.runAsync(
          () => until(
            () => container.read(botRoomProvider('wi-12')).room != null,
          ),
        );
        await tester.pump();
        expect(find.text('Fix the notch clock'), findsWidgets);
        expect(find.text('Stop'), findsOneWidget);
        expect(find.text('Park'), findsOneWidget);
        expect(find.text('Approve'), findsNothing);
        expect(find.text('The clock drifts after sleep.'), findsOneWidget);
        expect(find.text('Send Note'), findsOneWidget);
      },
    );

    testWidgets('each note goes out with its own key', (
      WidgetTester tester,
    ) async {
      final FakeWs socket = mac(bots: true);
      final ProviderContainer container = await open(tester, socket);
      container.listen<BotRoomState>(
        botRoomProvider('wi-12'),
        (BotRoomState? a, BotRoomState b) {},
      );
      await tester.runAsync(
        () =>
            until(() => container.read(botRoomProvider('wi-12')).room != null),
      );
      final BotRoomNotifier room = container.read(
        botRoomProvider('wi-12').notifier,
      );
      await tester.runAsync(() => room.steer('  Use the other clock.  '));
      await tester.runAsync(() => room.steer('Second note'));
      final List<Json> steers = socket.sent
          .where((Json m) => m['op'] == 'work.steer')
          .toList();
      expect(steers.length, 2);
      expect(steers.first['itemId'], 'wi-12');
      expect(steers.first['text'], 'Use the other clock.');
      expect(steers.first['key'], isA<String>());
      expect(steers.first['key'], isNot(steers.last['key']));
    });

    testWidgets('a note that failed is sent again with the same key', (
      WidgetTester tester,
    ) async {
      final FakeWs socket = mac(bots: true, failSteers: 1);
      final ProviderContainer container = await open(tester, socket);
      container.listen<BotRoomState>(
        botRoomProvider('wi-12'),
        (BotRoomState? a, BotRoomState b) {},
      );
      await tester.runAsync(
        () =>
            until(() => container.read(botRoomProvider('wi-12')).room != null),
      );
      final BotRoomNotifier room = container.read(
        botRoomProvider('wi-12').notifier,
      );
      expect(
        await tester.runAsync(() => room.steer('Use the other clock.')),
        isFalse,
      );
      expect(
        container.read(botRoomProvider('wi-12')).actionError?.code,
        'timeout',
      );
      expect(
        await tester.runAsync(() => room.steer('Use the other clock.')),
        isTrue,
      );
      final List<Json> steers = socket.sent
          .where((Json m) => m['op'] == 'work.steer')
          .toList();
      expect(steers.length, 2);
      expect(steers.first['key'], steers.last['key']);
    });

    testWidgets('a refused decision shows the Mac message', (
      WidgetTester tester,
    ) async {
      final FakeWs socket = mac(bots: true);
      final ProviderContainer container = await open(tester, socket);
      container.listen<BotRoomState>(
        botRoomProvider('wi-12'),
        (BotRoomState? a, BotRoomState b) {},
      );
      await tester.pumpWidget(
        app(container, const BotsRoomScreen(itemId: 'wi-12')),
      );
      await tester.runAsync(
        () =>
            until(() => container.read(botRoomProvider('wi-12')).room != null),
      );
      await tester.pump();
      await tester.runAsync(
        () => container
            .read(botRoomProvider('wi-12').notifier)
            .act(BotAction.park),
      );
      await tester.pump();
      expect(
        container.read(botRoomProvider('wi-12')).actionError?.code,
        'invalid',
      );
      expect(
        find.textContaining('A proposal cannot be parked.'),
        findsOneWidget,
      );
      final Json decide = socket.sent.firstWhere(
        (Json m) => m['op'] == 'work.decide',
      );
      expect(decide['action'], 'park');
      expect(decide['key'], isA<String>());
    });
  });
}
