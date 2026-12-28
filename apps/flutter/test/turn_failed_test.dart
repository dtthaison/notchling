import 'package:agent_console/core/protocol/models.dart';
import 'package:agent_console/features/chat/turn_failed_notice.dart';
import 'package:flutter_test/flutter_test.dart';

final DateTime _now = DateTime(2026, 11, 2, 12);

ChatMessage _message(ChatRole role, String text, {bool queued = false}) =>
    ChatMessage(id: text, role: role, text: text, time: _now, queued: queued);

Map<String, Object?> _wire({Object? turnFailed}) => <String, Object?>{
  'id': 'codex:s1',
  'name': 'Build the parser',
  'project': 'parser',
  'cwd': '/work/parser',
  'entrypoint': 'cli',
  'state': 'done',
  'control': 'job',
  'lastActivity': _now.millisecondsSinceEpoch.toDouble(),
  'turnFailed': ?turnFailed,
};

void main() {
  test('turn_failed_is_read_when_sent', () {
    expect(Session.fromJson(_wire(turnFailed: 'Out of quota.')).turnFailed, 'Out of quota.');
    expect(Session.fromJson(_wire()).turnFailed, isNull);
  });

  test('a_failure_is_said_unless_a_turn_runs_or_the_chat_shows_it', () {
    final List<ChatMessage> asked = <ChatMessage>[_message(ChatRole.user, 'hi')];
    expect(turnFailureToSay('Out of quota.', SessionState.done, asked), 'Out of quota.');
    expect(turnFailureToSay('Out of quota.', SessionState.running, asked), isNull);
    expect(turnFailureToSay(null, SessionState.done, asked), isNull);
    final List<ChatMessage> told = <ChatMessage>[
      ...asked,
      _message(ChatRole.assistant, 'Bad key sk-abc was refused'),
      _message(ChatRole.user, 'next', queued: true),
    ];
    expect(turnFailureToSay('Bad key *** was refused', SessionState.done, told), isNull);
    expect(turnFailureToSay('Out of quota.', SessionState.done, told), 'Out of quota.');
    final List<ChatMessage> later = <ChatMessage>[...told, _message(ChatRole.user, 'again')];
    expect(
      turnFailureToSay('Bad key *** was refused', SessionState.done, later),
      'Bad key *** was refused',
    );
  });

  test('a_clipped_reason_the_chat_shows_whole_is_not_said_again', () {
    final List<ChatMessage> told = <ChatMessage>[
      _message(ChatRole.user, 'hi'),
      _message(ChatRole.assistant, 'Bad key sk-1 was refused: <html><body>503</body></html>'),
    ];
    const String clipped = 'Bad key *** was refused: <html>…';
    expect(turnFailureToSay(clipped, SessionState.done, told), isNull);
    expect(turnFailureToSay('Out of quota…', SessionState.done, told), 'Out of quota…');
  });

  test('a_reason_with_nothing_to_compare_is_said_beside_another_message', () {
    final List<ChatMessage> told = <ChatMessage>[
      _message(ChatRole.user, 'hi'),
      _message(ChatRole.assistant, 'Working on it'),
    ];
    for (final String why in <String>['***', '…', '*** ***…']) {
      expect(turnFailureToSay(why, SessionState.done, told), why);
      final List<ChatMessage> same = <ChatMessage>[...told, _message(ChatRole.assistant, why)];
      expect(turnFailureToSay(why, SessionState.done, same), isNull);
    }
  });
}
