import 'dart:convert';
import 'dart:io';

import 'package:agent_console/app/theme/tokens.dart';
import 'package:agent_console/core/protocol/json.dart';
import 'package:agent_console/core/protocol/models.dart';
import 'package:agent_console/features/bots/bot_actions.dart';
import 'package:agent_console/features/bots/personal_bot_screen.dart';
import 'package:agent_console/l10n/app_localizations.dart';
import 'package:flutter/material.dart';
import 'package:flutter_localizations/flutter_localizations.dart';
import 'package:flutter_test/flutter_test.dart';

Json _fixture() {
  final Object? raw = jsonDecode(
    File('../../protocol/fixtures/BotsActionsResponse.json').readAsStringSync(),
  );
  return ((raw! as Map<String, Object?>)['data'])! as Json;
}

Widget _app(Widget child) => MaterialApp(
  theme: buildTheme(Brightness.light),
  locale: const Locale('en'),
  localizationsDelegates: const <LocalizationsDelegate<Object?>>[
    AppL10n.delegate,
    GlobalMaterialLocalizations.delegate,
    GlobalWidgetsLocalizations.delegate,
    GlobalCupertinoLocalizations.delegate,
  ],
  supportedLocales: AppL10n.supportedLocales,
  home: Scaffold(body: child),
);

void main() {
  test('cards_are_read_from_the_protocol_fixture_and_bad_rows_skipped', () {
    final Json data = _fixture();
    final List<ActionCard> cards = parseActionCards(<String, Object?>{
      'actions': <Object?>[...(data['actions']! as List<Object?>), 'junk'],
    });
    expect(cards.length, 2);
    expect(cards[0].kind, 'mail');
    expect(cards[0].to, <String>['team@example.com']);
    expect(cards[0].waiting, isTrue);
    expect(cards[1].kind, 'table');
    expect(cards[1].columns, <String>['From', 'Label']);
    expect(cards[1].issues, 0);
  });

  test('the_phone_never_offers_a_standing_grant', () {
    expect(phoneAnswers.contains('always'), isFalse);
    expect(phoneAnswers.contains('allow_chat'), isFalse);
    final List<ActionCard> cards = parseActionCards(_fixture());
    expect(cards[0].sha, isNotEmpty);
    expect(answersFor(cards[0]), <String>['allow_once', 'edit', 'deny']);
    expect(answersFor(cards[1]), isEmpty);
    final ActionCard inChat = parseActionCard(<String, Object?>{
      'id': 'a',
      'tool': 'mail.send',
      'state': 'pending',
      'chat': 'c1',
      'payloadSha256': 'h',
      'payload': <String, Object?>{'kind': 'table'},
    })!;
    expect(answersFor(inChat), <String>['allow_once', 'deny']);
  });

  test('a_card_the_phone_cannot_show_whole_offers_only_deny', () {
    ActionCard card(Json payload, {String sha = 'h'}) =>
        parseActionCard(<String, Object?>{
          'id': 'a',
          'tool': 'mail.send',
          'state': 'pending',
          'payloadSha256': sha,
          'payload': payload,
        })!;
    expect(answersFor(card(<String, Object?>{})), <String>['deny']);
    expect(
      answersFor(card(<String, Object?>{'kind': 'post', 'text': 'x'})),
      <String>['deny'],
    );
    expect(
      answersFor(card(<String, Object?>{'kind': 'text', 'text': 'x'}, sha: '')),
      <String>['deny'],
    );
    final ActionCard big = card(<String, Object?>{
      'kind': 'table',
      'columns': <String>['a'],
      'rows': List<List<String>>.generate(
        maxTableRows + 1,
        (int i) => <String>['$i'],
      ),
    });
    expect(big.rows.length, maxTableRows);
    expect(answersFor(big), <String>['deny']);
  });

  testWidgets('a_mail_card_shows_the_mail_and_answers_once', (
    WidgetTester tester,
  ) async {
    final List<String> said = <String>[];
    await tester.pumpWidget(
      _app(
        PersonalBotView(
          data: const PersonalBotData(bot: BotBadge(name: 'assistant')),
          onStopAll: () {},
          actions: parseActionCards(_fixture()),
          onAnswer: (ActionCard c, String a, Json? p) => said.add('${c.id} $a'),
        ),
      ),
    );
    expect(
      find.textContaining('team@example.com', findRichText: true),
      findsOneWidget,
    );
    expect(find.textContaining('Notes', findRichText: true), findsOneWidget);
    expect(find.text('billing'), findsOneWidget);
    expect(find.text('Judge: 0 issues'), findsOneWidget);
    expect(find.text('Standing grants are set on the Mac.'), findsOneWidget);
    await tester.tap(
      find.byKey(const ValueKey<String>('action-act-1-allow_once')),
    );
    expect(said, <String>['act-1 allow_once']);
  });

  testWidgets('change_text_sends_an_edit_with_the_new_body', (
    WidgetTester tester,
  ) async {
    Json? sent;
    await tester.pumpWidget(
      _app(
        SingleChildScrollView(
          child: ActionCardsView(
            cards: parseActionCards(_fixture()),
            onAnswer: (ActionCard c, String a, Json? p) => sent = p,
          ),
        ),
      ),
    );
    await tester.tap(find.byKey(const ValueKey<String>('action-act-1-edit')));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.byKey(const ValueKey<String>('action-edit-text')),
      'New notes.',
    );
    await tester.tap(find.text('Save Text'));
    await tester.pumpAndSettle();
    expect(sent?['kind'], 'mail');
    expect(sent?['body'], 'New notes.');
    expect(sent?['to'], <String>['team@example.com']);
  });
}
