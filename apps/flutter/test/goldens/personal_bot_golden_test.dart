import 'package:agent_console/app/theme/tokens.dart';
import 'package:agent_console/core/protocol/models.dart';
import 'package:agent_console/features/bots/personal_bot_screen.dart';
import 'package:agent_console/l10n/app_localizations.dart';
import 'package:flutter/material.dart';
import 'package:flutter_localizations/flutter_localizations.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

final PersonalBotData _data = PersonalBotData(
  bot: const BotBadge(
    name: 'assistant',
    title: 'Mira',
    avatar: 'M',
    colour: '#5b8def',
  ),
  memory: const <MemoryLine>[
    MemoryLine(text: 'Prefers short answers.', core: true),
    MemoryLine(text: 'Takes the train on Tuesdays.'),
  ],
  episodes: <EpisodeLine>[
    EpisodeLine(
      title: '- hello there → Hi.',
      when: DateTime.utc(2026, 12, 10, 8),
      turns: 1,
    ),
  ],
  day: '2026-12-10',
  journal: <JournalLine>[
    JournalLine(
      at: DateTime.utc(2026, 12, 10, 7),
      step: 'routine_started',
      trigger: 'morning-brief',
    ),
    JournalLine(
      at: DateTime.utc(2026, 12, 10, 7, 2),
      step: 'routine_ended',
      trigger: 'morning-brief',
    ),
  ],
);

DateTime _asIs(DateTime t) => t;

Widget _screen(Brightness brightness) => ProviderScope(
  child: MaterialApp(
    debugShowCheckedModeBanner: false,
    theme: buildTheme(brightness),
    locale: const Locale('en'),
    localizationsDelegates: const <LocalizationsDelegate<Object?>>[
      AppL10n.delegate,
      GlobalMaterialLocalizations.delegate,
      GlobalWidgetsLocalizations.delegate,
      GlobalCupertinoLocalizations.delegate,
    ],
    supportedLocales: AppL10n.supportedLocales,
    home: Scaffold(
      body: PersonalBotView(
        data: _data,
        stopped: 1,
        onStopAll: () {},
        shown: _asIs,
      ),
    ),
  ),
);

void main() {
  for (final Brightness b in Brightness.values) {
    testWidgets('personal_bot_${b.name}', (WidgetTester tester) async {
      tester.view.physicalSize = const Size(390, 760);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(_screen(b));
      await tester.pumpAndSettle();
      await expectLater(
        find.byType(PersonalBotView),
        matchesGoldenFile('personal_bot_${b.name}.png'),
      );
    });
  }
}
