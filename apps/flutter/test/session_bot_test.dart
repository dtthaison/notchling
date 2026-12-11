import 'package:agent_console/core/protocol/models.dart';
import 'package:flutter_test/flutter_test.dart';

Map<String, Object?> _wire({Object? bot}) => <String, Object?>{
  'id': 's1',
  'name': 'Morning brief',
  'project': 'assistant',
  'cwd': '/bots/assistant',
  'entrypoint': 'cli',
  'state': 'done',
  'control': 'viewOnly',
  'lastActivity': 1793541465000.0,
  'bot': ?bot,
};

void main() {
  test('a_bot_session_carries_its_badge', () {
    final Session s = Session.fromJson(
      _wire(bot: <String, Object?>{'name': 'assistant', 'title': 'Assistant', 'avatar': 'A', 'colour': '#5b8def'}),
    );
    expect(s.bot?.name, 'assistant');
    expect(s.bot?.title, 'Assistant');
    expect(s.bot?.avatar, 'A');
    expect(s.bot?.colour, '#5b8def');
    expect(s.bot?.paused, isFalse);
  });

  test('an_older_mac_or_a_bad_badge_reads_as_no_bot', () {
    for (final Object? value in <Object?>[null, 'assistant', 1, <Object?>[], <String, Object?>{'title': 'x'}]) {
      expect(Session.fromJson(_wire(bot: value)).bot, isNull, reason: '$value');
    }
    final Session plain = Session.fromJson(_wire());
    expect(plain.name, 'Morning brief');
    expect(plain.bot, isNull);
  });
}
