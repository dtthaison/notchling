import 'dart:convert';
import 'dart:io';

import 'package:agent_console/app/theme/tokens.dart';
import 'package:agent_console/core/protocol/models.dart';
import 'package:agent_console/features/bots/bot_secrets.dart';
import 'package:agent_console/features/bots/personal_bot_screen.dart';
import 'package:agent_console/l10n/app_localizations.dart';
import 'package:flutter/material.dart';
import 'package:flutter_localizations/flutter_localizations.dart';
import 'package:flutter_test/flutter_test.dart';

Map<String, Object?> fixture(String name) {
  final String text = File(
    '../../protocol/fixtures/$name.json',
  ).readAsStringSync();
  return jsonDecode(text) as Map<String, Object?>;
}

Widget app(Widget body) => MaterialApp(
  theme: buildTheme(Brightness.light),
  locale: const Locale('en'),
  localizationsDelegates: const <LocalizationsDelegate<Object?>>[
    AppL10n.delegate,
    GlobalMaterialLocalizations.delegate,
    GlobalWidgetsLocalizations.delegate,
    GlobalCupertinoLocalizations.delegate,
  ],
  supportedLocales: AppL10n.supportedLocales,
  home: Scaffold(body: body),
);

void main() {
  test('the_secrets_reply_is_read_from_the_wire_and_bad_rows_are_skipped', () {
    final Map<String, Object?> data =
        fixture('BotsSecretsResponse')['data']! as Map<String, Object?>;
    final List<SecretRuleLine> rows = parseSecrets(data);
    expect(rows.length, 2);
    expect(rows[0].entry, 'notion-assistant');
    expect(rows[0].until, isNull);
    expect(rows[0].owner, 'bot');
    expect(rows[0].usesThisWeek, 3);
    expect(rows[1].ownerTurnsOnly, isTrue);
    expect(rows[1].tainted, isTrue);
    expect(rows[1].until, isNotNull);
    expect(
      parseSecrets(<String, Object?>{
        'rules': <Object?>[
          'junk',
          <String, Object?>{'entry': 'x'},
        ],
      }),
      isEmpty,
    );
    expect(parseSecrets(<String, Object?>{}), isEmpty);
  });

  testWidgets('each_secret_shows_its_end_and_uses_and_revoke_names_it', (
    WidgetTester tester,
  ) async {
    final List<String> revoked = <String>[];
    await tester.pumpWidget(
      app(
        PersonalBotView(
          data: const PersonalBotData(bot: BotBadge(name: 'assistant')),
          onStopAll: () {},
          shown: (DateTime t) => t,
          secrets: <SecretRuleLine>[
            const SecretRuleLine(
              entry: 'notion-assistant',
              connector: 'notion',
              usesThisWeek: 3,
            ),
            SecretRuleLine(
              entry: 'gmail-read',
              connector: 'gmail',
              until: DateTime.utc(2027, 3, 10),
              ownerTurnsOnly: true,
            ),
          ],
          onRevoke: revoked.add,
        ),
      ),
    );
    expect(find.text('Secrets'), findsOneWidget);
    expect(find.text('notion-assistant · notion'), findsOneWidget);
    expect(
      find.text('Until you revoke it · Used 3 times this week'),
      findsOneWidget,
    );
    expect(
      find.text('Until Mar 10, 2027 · Used 0 times this week · Your turns only'),
      findsOneWidget,
    );
    await tester.tap(find.byKey(const ValueKey<String>('revoke-gmail-read')));
    expect(revoked, <String>['gmail-read']);
  });

  testWidgets('an_older_mac_without_secrets_shows_no_section', (
    WidgetTester tester,
  ) async {
    await tester.pumpWidget(
      app(
        PersonalBotView(
          data: const PersonalBotData(bot: BotBadge(name: 'assistant')),
          onStopAll: () {},
        ),
      ),
    );
    expect(find.text('Secrets'), findsNothing);
    await tester.pumpWidget(
      app(
        PersonalBotView(
          data: const PersonalBotData(bot: BotBadge(name: 'assistant')),
          onStopAll: () {},
          secrets: const <SecretRuleLine>[],
        ),
      ),
    );
    expect(find.text('This bot uses no secrets.'), findsOneWidget);
  });
}
