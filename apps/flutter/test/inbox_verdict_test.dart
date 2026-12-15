import 'package:agent_console/app/widgets/common.dart';
import 'package:agent_console/core/net/bridge_client.dart';
import 'package:agent_console/core/protocol/bots_models.dart';
import 'package:agent_console/core/protocol/models.dart';
import 'package:agent_console/core/protocol/json.dart';
import 'package:agent_console/features/connection/connection.dart';
import 'package:agent_console/features/inbox/inbox_notifier.dart';
import 'package:agent_console/features/inbox/inbox_screen.dart';
import 'package:agent_console/features/inbox/verdict_edit.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

import 'support/harness.dart';

class _Fixed extends InboxNotifier {
  _Fixed(this.fixed);
  final InboxState fixed;
  @override
  InboxState build() => fixed;
}

class _Client implements BridgeClient {
  final List<(String, Json)> sent = <(String, Json)>[];
  int lists = 0;

  @override
  bool get isConnected => true;

  @override
  Stream<BridgeEvent> get events => const Stream<BridgeEvent>.empty();

  @override
  Future<Json> request(String op, [Json params = const <String, Object?>{}, Duration? timeout, int? idOverride]) async {
    sent.add((op, params));
    return <String, Object?>{'ok': true};
  }

  @override
  Future<List<InboxItem>> inboxList() async {
    lists += 1;
    return <InboxItem>[];
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnimplementedError('${invocation.memberName}');
}

const String _comment = 'Reproduced on `bbbbbbb` with `repro_issue_5`.';

Map<String, Object?> _verdict({Map<String, Object?> extra = const <String, Object?>{}}) => <String, Object?>{
      'repo': 'octo/hello',
      'number': 5,
      'url': 'https://github.com/octo/hello/issues/5',
      'outcome': 'reproduced',
      'trust': 'collaborator',
      'confidence': 'high',
      'comment': _comment,
      'slot': 'repro_issue_5',
      'status': 'Todo',
      'label': 'notchling:queued',
      'closes': false,
      'editable': true,
      ...extra,
    };

InboxItem card({Object? verdict}) => InboxItem.fromJson(<String, Object?>{
      'id': 'verify-post:octo/hello#5:1',
      'kind': 'consent',
      'title': 'Post the verdict on octo/hello #5?',
      'detail': '$_comment\n\nMoves it to Todo',
      'createdMs': 1000,
      'actions': <Object?>[
        <String, Object?>{'id': 'send', 'label': 'Send', 'primary': true},
        <String, Object?>{'id': 'discard', 'label': 'Skip', 'primary': false},
      ],
      'state': 'open',
      'seen': false,
      'verdict': ?verdict,
    });

Future<void> show(WidgetTester tester, InboxItem item) async {
  await tester.pumpWidget(ProviderScope(
    overrides: [
      inboxProvider.overrideWith(() => _Fixed(InboxState(phase: InboxPhase.ready, items: <InboxItem>[item]))),
    ],
    child: host(const Scaffold(body: InboxScreen()), locale: const Locale('en'), screen: true),
  ));
  await tester.pump();
}

Future<void> sheet(WidgetTester tester, VerdictSave save) async {
  await tester.pumpWidget(host(
    Scaffold(body: VerdictEditSheet(text: _comment, save: save)),
    locale: const Locale('en'),
    screen: true,
  ));
  await tester.pump();
}

void main() {
  test('verdict is read with a fallback for older Macs and odd values', () {
    final VerdictCard? read = card(verdict: _verdict()).verdict;
    expect(read, isNotNull);
    expect(read!.repo, 'octo/hello');
    expect(read.number, 5);
    expect(read.outcome, 'reproduced');
    expect(read.label, 'notchling:queued');
    expect(read.slot, 'repro_issue_5');
    expect(read.canEdit, isTrue);
    expect(read.closes, isFalse);
    expect(read.editable, isTrue);
    expect(card().verdict, isNull);
    expect(card(verdict: 'text').verdict, isNull);
    final VerdictCard bare = card(verdict: <String, Object?>{'number': 'x'}).verdict!;
    expect(bare.number, isNull);
    expect(bare.editable, isFalse);
    expect(VerdictCard.read(<String, Object?>{'editable': true})!.canEdit, isFalse);
    expect(card(verdict: _verdict()).closed(state: 'answered').verdict, isNotNull);
  });

  testWidgets('a verdict card shows its lines read only, with Send, Skip and Edit Text', (WidgetTester tester) async {
    await show(tester, card(verdict: _verdict()));
    expect(find.text('What Send posts on GitHub'), findsOneWidget);
    expect(find.text('Issue octo/hello #5'), findsOneWidget);
    expect(find.text('Verdict: reproduced'), findsOneWidget);
    expect(find.text('Written by a collaborator'), findsOneWidget);
    expect(find.text('Code checked the evidence'), findsOneWidget);
    expect(find.text('Moves it to Todo'), findsOneWidget);
    expect(find.text('Adds the label notchling:queued'), findsOneWidget);
    expect(find.byKey(const ValueKey<String>('verdict-comment')), findsOneWidget);
    expect(find.text('$_comment\n\nMoves it to Todo'), findsNothing);
    expect(find.widgetWithText(PrimaryButton, 'Send'), findsOneWidget);
    expect(find.widgetWithText(SecondaryButton, 'Skip'), findsOneWidget);
    expect(find.widgetWithText(SecondaryButton, 'Edit Text'), findsOneWidget);
  });

  testWidgets('a closing verdict from a stranger says so, an unknown outcome shows as sent, no edit when not editable', (WidgetTester tester) async {
    await show(
      tester,
      card(
        verdict: _verdict(extra: <String, Object?>{
          'outcome': 'odd_new_word',
          'trust': 'stranger',
          'confidence': 'low',
          'closes': true,
          'label': null,
          'editable': false,
        }),
      ),
    );
    expect(find.text('Verdict: odd_new_word'), findsOneWidget);
    expect(find.text('Written by someone outside the project'), findsOneWidget);
    expect(find.text('No code checked the evidence'), findsOneWidget);
    expect(find.text('Closes it as not planned'), findsOneWidget);
    expect(find.text('Moves it to Todo'), findsNothing);
    expect(find.textContaining('Adds the label'), findsNothing);
    expect(find.text('Edit Text'), findsNothing);
  });

  testWidgets('an item without verdict renders as before', (WidgetTester tester) async {
    await show(tester, card());
    expect(find.text('$_comment\n\nMoves it to Todo'), findsOneWidget);
    expect(find.text('What Send posts on GitHub'), findsNothing);
    expect(find.text('Edit Text'), findsNothing);
    expect(find.widgetWithText(PrimaryButton, 'Send'), findsOneWidget);
    expect(find.widgetWithText(SecondaryButton, 'Skip'), findsOneWidget);
  });

  testWidgets('the edit sheet saves only a changed text', (WidgetTester tester) async {
    final List<String> saved = <String>[];
    await sheet(tester, (String text) async => saved.add(text));
    expect(find.text('Edit the comment'), findsOneWidget);
    expect(tester.widget<PrimaryButton>(find.widgetWithText(PrimaryButton, 'Save')).onPressed, isNull);
    await tester.enterText(find.byKey(const ValueKey<String>('verdict-edit-text')), 'Thanks, reproduced.');
    await tester.pump();
    await tester.tap(find.widgetWithText(PrimaryButton, 'Save'));
    await tester.pump();
    expect(saved, <String>['Thanks, reproduced.']);
  });

  testWidgets('a verdict without a comment falls back to the detail', (WidgetTester tester) async {
    await show(tester, card(verdict: _verdict(extra: <String, Object?>{'comment': null})));
    expect(find.text('$_comment\n\nMoves it to Todo'), findsOneWidget);
    expect(find.byKey(const ValueKey<String>('verdict-comment')), findsNothing);
  });

  testWidgets('the edit sheet treats only added spaces as unchanged', (WidgetTester tester) async {
    final List<String> saved = <String>[];
    await sheet(tester, (String text) async => saved.add(text));
    await tester.enterText(find.byKey(const ValueKey<String>('verdict-edit-text')), '  $_comment \n');
    await tester.pump();
    expect(tester.widget<PrimaryButton>(find.widgetWithText(PrimaryButton, 'Save')).onPressed, isNull);
    await tester.enterText(find.byKey(const ValueKey<String>('verdict-edit-text')), '$_comment More.');
    await tester.pump();
    expect(tester.widget<PrimaryButton>(find.widgetWithText(PrimaryButton, 'Save')).onPressed, isNotNull);
  });

  testWidgets('an older Mac without the op gets a clear line, not a crash', (WidgetTester tester) async {
    await sheet(tester, (String text) async {
      throw const BridgeException('invalid', 'No such op "bots.verdictEdit".');
    });
    await tester.enterText(find.byKey(const ValueKey<String>('verdict-edit-text')), 'New text');
    await tester.pump();
    await tester.tap(find.widgetWithText(PrimaryButton, 'Save'));
    await tester.pump();
    expect(find.text("This Mac can't take edits from the phone. Edit the text on the Mac."), findsOneWidget);
    expect(tester.widget<PrimaryButton>(find.widgetWithText(PrimaryButton, 'Save')).onPressed, isNull);
    expect(tester.takeException(), isNull);
  });

  testWidgets('another refusal shows the bridge error and keeps the text', (WidgetTester tester) async {
    await sheet(tester, (String text) async {
      throw const BridgeException('invalid', 'That verdict has no open card.');
    });
    await tester.enterText(find.byKey(const ValueKey<String>('verdict-edit-text')), 'New text');
    await tester.pump();
    await tester.tap(find.widgetWithText(PrimaryButton, 'Save'));
    await tester.pump();
    expect(find.textContaining('That verdict has no open card.'), findsOneWidget);
    expect(find.text('New text'), findsOneWidget);
  });

  testWidgets('Edit Text sends bots.verdictEdit for the card and reloads the Inbox', (WidgetTester tester) async {
    final _Client client = _Client();
    await tester.pumpWidget(ProviderScope(
      overrides: [
        bridgeClientProvider.overrideWith((Ref ref) => client),
        inboxProvider.overrideWith(() => _Fixed(InboxState(phase: InboxPhase.ready, items: <InboxItem>[card(verdict: _verdict())]))),
      ],
      child: host(const Scaffold(body: InboxScreen()), locale: const Locale('en'), screen: true),
    ));
    await tester.pump();
    await tester.tap(find.widgetWithText(SecondaryButton, 'Edit Text'));
    await tester.pumpAndSettle();
    expect(find.text('repro_issue_5'), findsOneWidget);
    await tester.enterText(find.byKey(const ValueKey<String>('verdict-edit-text')), 'Thanks, reproduced.');
    await tester.pump();
    await tester.tap(find.widgetWithText(PrimaryButton, 'Save'));
    await tester.pumpAndSettle();
    expect(client.sent.single.$1, 'bots.verdictEdit');
    expect(client.sent.single.$2, <String, Object?>{'itemId': 'verify-post:octo/hello#5:1', 'text': 'Thanks, reproduced.'});
    expect(find.text('Edit the comment'), findsNothing);
    expect(client.lists, 1);
  });
}
