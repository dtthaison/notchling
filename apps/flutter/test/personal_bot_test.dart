import 'package:agent_console/app/theme/tokens.dart';
import 'package:agent_console/core/protocol/models.dart';
import 'package:agent_console/features/bots/personal_bot_screen.dart';
import 'package:agent_console/l10n/app_localizations.dart';
import 'package:flutter/material.dart';
import 'package:flutter_localizations/flutter_localizations.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test(
    'memory_and_journal_are_read_from_the_wire_and_bad_rows_are_skipped',
    () {
      final PersonalBotData data = parsePersonalBot(
        const BotBadge(name: 'assistant'),
        <String, Object?>{
          'entries': <Object?>[
            <String, Object?>{
              'id': 'm1',
              'text': 'Prefers short answers.',
              'core': true,
            },
            <String, Object?>{'id': 'm2'},
            'junk',
          ],
          'episodes': <Object?>[
            <String, Object?>{
              'id': 'e1',
              'title': '- hi → Hi.',
              'when': 1765400000000,
              'turns': 2,
            },
          ],
        },
        <String, Object?>{
          'day': '2026-12-10',
          'steps': <Object?>[
            <String, Object?>{
              'at': 1765350000000,
              'step': 'routine_started',
              'trigger': 'morning-brief',
            },
          ],
        },
      );
      expect(data.memory.length, 1);
      expect(data.memory.first.core, isTrue);
      expect(data.episodes.single.turns, 2);
      expect(data.day, '2026-12-10');
      expect(data.journal.single.trigger, 'morning-brief');
      final PersonalBotData empty = parsePersonalBot(
        const BotBadge(name: 'assistant'),
        <String, Object?>{},
        <String, Object?>{},
      );
      expect(empty.memory, isEmpty);
      expect(empty.journal, isEmpty);
    },
  );

  test('the_screen_shows_the_bot_of_a_session_else_the_assistant', () {
    expect(personalBotOf(const <Session>[]).name, 'assistant');
  });

  testWidgets('stop_all_calls_back_and_shows_how_many_stopped', (
    WidgetTester tester,
  ) async {
    int pressed = 0;
    await tester.pumpWidget(
      MaterialApp(
        theme: buildTheme(Brightness.light),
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
            data: const PersonalBotData(bot: BotBadge(name: 'assistant')),
            stopped: 2,
            onStopAll: () => pressed++,
          ),
        ),
      ),
    );
    await tester.tap(find.byKey(const ValueKey<String>('stop-all')));
    expect(pressed, 1);
    expect(find.text('Stopped 2 answers'), findsOneWidget);
    expect(find.text('Nothing remembered yet.'), findsOneWidget);
    expect(find.text('Nothing happened this day.'), findsOneWidget);
  });

  testWidgets('journal_steps_show_words_and_times_show_in_the_phones_zone', (
    WidgetTester tester,
  ) async {
    await tester.pumpWidget(
      MaterialApp(
        theme: buildTheme(Brightness.light),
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
            data: PersonalBotData(
              bot: const BotBadge(name: 'assistant'),
              episodes: <EpisodeLine>[
                EpisodeLine(
                  title: '- hi → Hi.',
                  when: DateTime.utc(2026, 12, 10, 23),
                  turns: 1,
                ),
              ],
              journal: <JournalLine>[
                JournalLine(
                  at: DateTime.utc(2026, 12, 10, 7),
                  step: 'routine_started',
                  trigger: 'morning-brief',
                ),
                JournalLine(at: DateTime.utc(2026, 12, 10, 8), step: 'failed'),
                JournalLine(at: DateTime.utc(2026, 12, 10, 9), step: 'parked'),
                JournalLine(
                  at: DateTime.utc(2026, 12, 10, 10),
                  step: 'new_kind',
                ),
              ],
            ),
            onStopAll: () {},
            shown: (DateTime t) => t.add(const Duration(hours: 7)),
          ),
        ),
      ),
    );
    expect(find.text('Routine started · morning-brief'), findsOneWidget);
    expect(find.text('Chat reply failed'), findsOneWidget);
    expect(find.text('Chat reply held by a usage limit'), findsOneWidget);
    expect(find.text('Something else happened'), findsOneWidget);
    expect(find.text('Chat reply ended'), findsNothing);
    expect(find.textContaining('routine_started'), findsNothing);
    expect(find.text('14:00'), findsOneWidget);
    expect(find.text('hi → Hi.'), findsOneWidget);
    expect(find.textContaining('Dec 11, 2026'), findsOneWidget);
  });
}
