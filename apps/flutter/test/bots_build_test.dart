import 'dart:convert';
import 'dart:io';

import 'package:agent_console/core/protocol/bots_models.dart';
import 'package:agent_console/core/protocol/generated.dart' as wire;
import 'package:agent_console/core/protocol/models.dart' show InboxItem;
import 'package:agent_console/features/bots/bots_board_screen.dart';
import 'package:agent_console/features/bots/bots_notifier.dart';
import 'package:agent_console/features/bots/bots_room_screen.dart';
import 'package:agent_console/features/inbox/inbox_screen.dart';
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

Json grantItem() =>
    ((dataOf('InboxListResponse.grant')['items']! as List<Object?>).single!
            as Map<Object?, Object?>)
        .cast<String, Object?>();

void main() {
  group('the build fields', () {
    test('the room fixture with a build reads progress, pr, checks, proof', () {
      final BotRoom room = BotRoom.fromJson(dataOf('WorkGetResponse.build'));
      final BotItem item = room.item;
      expect(item.detail, 'ci');
      expect(item.progress?.detail, 'ci');
      expect(item.progress?.fixRounds, 1);
      expect(item.progress?.checkMs, 184000);
      expect(item.progress?.weekShare, 0.42);
      expect(item.pullRequest?.number, 57);
      expect(item.pullRequest?.draft, isTrue);
      expect(item.checks?.passed, 3);
      expect(item.checks?.running, 1);
      expect(item.proofReady, isTrue);
      final wire.WorkGetResponseData generated =
          wire.WorkGetResponseData.fromJson(dataOf('WorkGetResponse.build'));
      expect(generated.item.proofReady, isTrue);
      expect(generated.item.pr?.number, 57);
    });

    test('an older Mac sends none of them and the item reads as before', () {
      final BotItem item = BotRoom.fromJson(dataOf('WorkGetResponse')).item;
      expect(item.progress, isNull);
      expect(item.pullRequest, isNull);
      expect(item.checks, isNull);
      expect(item.proofReady, isFalse);
    });

    test('a pull request link that is not on GitHub is dropped', () {
      final BotItem item = BotItem.fromJson(<String, Object?>{
        'id': 'a',
        'pr': <String, Object?>{
          'number': 4,
          'url': 'https://evil.example/pull/4',
          'draft': false,
        },
        'progress': <String, Object?>{
          'pr': <String, Object?>{
            'number': 4,
            'url': 'javascript:alert(1)',
            'draft': false,
          },
        },
      });
      expect(item.pullRequest, isNull);
    });

    test('the proof fixture reads checks, review and writer', () {
      final BotProof proof = BotProof.fromJson(
        (dataOf('WorkProofResponse')['proof']! as Map<Object?, Object?>)
            .cast<String, Object?>(),
      );
      expect(proof.commits.length, 3);
      expect(proof.reproMain, 'fail');
      expect(proof.reproBranch, 'pass');
      expect(proof.checks.first.kind, 'full');
      expect(proof.files, 3);
      expect(proof.reviewVerdict, 'merge');
      expect(proof.must, 0);
      expect(proof.writerModel, 'gpt-6.2-sol');
      expect(proof.tokens, 210000);
    });

    test('the grant fixture reads its lists, powers and end', () {
      final InboxItem item = InboxItem.fromJson(grantItem());
      final GrantCard grant = item.grant!;
      expect(grant.bot, 'builder');
      expect(grant.tools, <String>['cargo', 'git']);
      expect(grant.network, isFalse);
      expect(grant.publish, <String>['push', 'draft_pr']);
      expect(grant.checks, isTrue);
      expect(grant.writer?.model, 'gpt-6.2-sol');
      expect(grant.stepUp?.tool, 'claude');
      expect(grant.expiresAt, 1794141465000);
      expect(InboxItem.fromJson(<String, Object?>{'id': 'x'}).grant, isNull);
      expect(
        InboxItem.fromJson(<String, Object?>{'id': 'x', 'grant': 4}).grant,
        isNull,
      );
    });
  });

  group('the screens', () {
    FakeWs mac({bool proof = true}) => FakeWs(
      onSend: (FakeWs s, Json m) {
        switch (m['op']) {
          case 'hello':
            s.reply(m['id']!, data: <String, Object?>{'version': 1});
          case 'work.list':
            s.reply(m['id']!, data: <String, Object?>{'items': <Object?>[]});
          case 'work.get':
            s.reply(m['id']!, data: dataOf('WorkGetResponse.build'));
          case 'work.outputs':
            s.reply(m['id']!, data: dataOf('WorkOutputsResponse'));
          case 'work.proof':
            if (proof) {
              s.reply(m['id']!, data: dataOf('WorkProofResponse'));
            } else {
              s.fail(m['id']!, 'invalid', 'No such op "work.proof".');
            }
          default:
            s.reply(m['id']!, data: const <String, Object?>{});
        }
      },
    );

    Widget app(ProviderContainer container, Widget child) =>
        UncontrolledProviderScope(
          container: container,
          child: host(child, screen: true),
        );

    Future<ProviderContainer> room(WidgetTester tester, FakeWs socket) async {
      tester.view.physicalSize = const Size(900, 4000);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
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
      await tester.pumpWidget(
        app(container, const BotsRoomScreen(itemId: 'wi-12')),
      );
      await tester.runAsync(
        () =>
            until(() => container.read(botRoomProvider('wi-12')).room != null),
      );
      await tester.pump();
      return container;
    }

    FakeWs buildMac({
      Json Function()? get,
      void Function(FakeWs s, Object id)? onProof,
    }) => FakeWs(
      onSend: (FakeWs s, Json m) {
        switch (m['op']) {
          case 'hello':
            s.reply(m['id']!, data: <String, Object?>{'version': 1});
          case 'work.list':
            s.reply(m['id']!, data: <String, Object?>{'items': <Object?>[]});
          case 'work.get':
            s.reply(
              m['id']!,
              data: get?.call() ?? dataOf('WorkGetResponse.build'),
            );
          case 'work.outputs':
            s.reply(m['id']!, data: dataOf('WorkOutputsResponse'));
          case 'work.proof':
            if (onProof != null) {
              onProof(s, m['id']!);
            } else {
              s.reply(m['id']!, data: dataOf('WorkProofResponse'));
            }
          default:
            s.reply(m['id']!, data: const <String, Object?>{});
        }
      },
    );

    testWidgets('the room shows the step, the pull request and its checks', (
      WidgetTester tester,
    ) async {
      await room(tester, mac());
      expect(find.text('PROGRESS'), findsOneWidget);
      expect(find.text('Waiting for CI'), findsWidgets);
      expect(find.text('Pull request #57, draft'), findsOneWidget);
      expect(find.byType(SelectableText), findsOneWidget);
      expect(find.text('Copy Link'), findsOneWidget);
      expect(find.text('3 passed · 1 running'), findsOneWidget);
      expect(
        find.text('Fix rounds 1 · Review rounds 1 · CI rounds 1'),
        findsOneWidget,
      );
      expect(find.text('Checks took 3m 4s'), findsOneWidget);
      expect(find.text('42% of the week\'s budget'), findsOneWidget);
      expect(find.text('ci'), findsNothing);
      expect(find.text('Commit 9c1e4f2a7b'), findsOneWidget);
    });

    testWidgets('the room hides an unknown step on a build item', (
      WidgetTester tester,
    ) async {
      await room(
        tester,
        buildMac(
          get: () {
            final Json data = dataOf('WorkGetResponse.build');
            final Json item = (data['item']! as Map<Object?, Object?>)
                .cast<String, Object?>();
            final Json progress = (item['progress']! as Map<Object?, Object?>)
                .cast<String, Object?>();
            item['detail'] = 'future_step';
            progress['detail'] = 'future_step';
            item['progress'] = progress;
            data['item'] = item;
            return data;
          },
        ),
      );
      expect(find.text('PROGRESS'), findsOneWidget);
      expect(find.text('Pull request #57, draft'), findsOneWidget);
      expect(find.text('future_step'), findsNothing);
    });

    testWidgets('the room shows the proof the Mac sends', (
      WidgetTester tester,
    ) async {
      final FakeWs socket = mac();
      await room(tester, socket);
      expect(find.text('PROOF'), findsOneWidget);
      expect(
        find.text('The test on main: failed. On the branch: passed.'),
        findsOneWidget,
      );
      expect(find.text('3 files, 58 lines'), findsOneWidget);
      expect(find.text('Zone: passed'), findsOneWidget);
      expect(
        find.text('Review by gemini-4-carbon: approved after 1 round'),
        findsOneWidget,
      );
      expect(find.text('0 must fix, 1 should fix'), findsOneWidget);
      expect(find.text('3.5 units, 210000 tokens'), findsOneWidget);
      expect(
        find.text('Written by gpt-6.2-sol in codex at high'),
        findsOneWidget,
      );
      expect(socket.sent.where((Json m) => m['op'] == 'work.proof').length, 1);
    });

    testWidgets(
      'the proof hides review and writer lines while their models are empty',
      (WidgetTester tester) async {
        await room(
          tester,
          buildMac(
            onProof: (FakeWs s, Object id) {
              final Json data = dataOf('WorkProofResponse');
              final Json proof = (data['proof']! as Map<Object?, Object?>)
                  .cast<String, Object?>();
              proof['review'] = <String, Object?>{
                'model': '',
                'rounds': 0,
                'verdict': 'merge',
              };
              proof['writer'] = <String, Object?>{
                'model': '',
                'tool': '',
                'effort': '',
              };
              data['proof'] = proof;
              s.reply(id, data: data);
            },
          ),
        );
        expect(find.text('PROOF'), findsOneWidget);
        expect(find.text('Zone: passed'), findsOneWidget);
        expect(find.textContaining('Review by'), findsNothing);
        expect(find.textContaining('Written by'), findsNothing);
      },
    );

    testWidgets('a Mac that refuses the proof leaves the rest of the room', (
      WidgetTester tester,
    ) async {
      await room(tester, mac(proof: false));
      expect(find.text('Couldn\'t load the proof.'), findsOneWidget);
      expect(find.text('Pull request #57, draft'), findsOneWidget);
    });

    testWidgets('a refresh whose proof fails clears the earlier proof', (
      WidgetTester tester,
    ) async {
      bool failProof = false;
      final ProviderContainer container = await room(
        tester,
        buildMac(
          onProof: (FakeWs s, Object id) {
            if (failProof) {
              s.fail(id, 'invalid', 'No proof.');
            } else {
              s.reply(id, data: dataOf('WorkProofResponse'));
            }
          },
        ),
      );
      expect(find.text('Zone: passed'), findsOneWidget);
      failProof = true;
      await tester.runAsync(
        () => container.read(botRoomProvider('wi-12').notifier).refresh(),
      );
      await tester.pump();
      expect(container.read(botRoomProvider('wi-12')).proof, isNull);
      expect(find.text('Zone: passed'), findsNothing);
      expect(find.text('Couldn\'t load the proof.'), findsOneWidget);
    });

    testWidgets('a missing proof object leaves the rest of the room', (
      WidgetTester tester,
    ) async {
      await room(
        tester,
        buildMac(
          onProof: (FakeWs s, Object id) =>
              s.reply(id, data: <String, Object?>{'proof': null}),
        ),
      );
      expect(find.text('Couldn\'t load the proof.'), findsOneWidget);
      expect(find.text('Pull request #57, draft'), findsOneWidget);
    });

    testWidgets('a board row names the step and hides an unknown one', (
      WidgetTester tester,
    ) async {
      BotItem item(String? detail) => BotItem.fromJson(<String, Object?>{
        'id': 'a',
        'title': 'Fix the clock',
        'shown': 'review',
        'detail': detail,
      });
      await tester.pumpWidget(host(BotItemRow(item: item('re_reviewing'))));
      expect(find.textContaining('Reviewing again'), findsOneWidget);
      await tester.pumpWidget(host(BotItemRow(item: item('limit'))));
      expect(find.textContaining('Limit reached'), findsNothing);
      await tester.pumpWidget(host(BotItemRow(item: item('some new word'))));
      expect(find.textContaining('some new word'), findsNothing);
      expect(find.textContaining('Review'), findsOneWidget);
    });

    testWidgets('the grant card lists what the bot asks for', (
      WidgetTester tester,
    ) async {
      await tester.pumpWidget(
        ProviderScope(
          child: host(
            InboxCard(item: InboxItem.fromJson(grantItem()), busy: false),
          ),
        ),
      );
      expect(find.text('What it asks for'), findsOneWidget);
      expect(find.text('In the project notchling'), findsOneWidget);
      expect(find.text('For the bot builder'), findsOneWidget);
      expect(find.text('It may use cargo, git'), findsOneWidget);
      expect(
        find.text('It may change files in crates/app/, docs/'),
        findsOneWidget,
      );
      expect(find.text('It may run cargo test'), findsOneWidget);
      expect(find.text('It has no network'), findsOneWidget);
      expect(
        find.text(
          'Notchling may push its branch, open a draft pull request for it on GitHub',
        ),
        findsOneWidget,
      );
      expect(
        find.text('Its checks run on a machine marked for checks, else on the Mac'),
        findsOneWidget,
      );
      expect(
        find.text('It writes with gpt-6.2-sol in codex at high'),
        findsOneWidget,
      );
      expect(
        find.text('When that fails, it steps up to opus in claude at xhigh'),
        findsOneWidget,
      );
      expect(find.text('Open on Mac'), findsOneWidget);
      expect(find.text('Deny'), findsOneWidget);
    });

    testWidgets('a card with no grant shows no grant lines', (
      WidgetTester tester,
    ) async {
      await tester.pumpWidget(
        ProviderScope(
          child: host(
            InboxCard(
              item: InboxItem.fromJson(<String, Object?>{
                'id': 'c',
                'kind': 'consent',
                'title': 'Asks',
                'detail': '',
                'createdMs': 1,
                'state': 'open',
              }),
              busy: false,
            ),
          ),
        ),
      );
      expect(find.text('What it asks for'), findsNothing);
    });
  });
}
