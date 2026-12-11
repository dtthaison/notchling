import 'package:agent_console/core/protocol/models.dart';
import 'package:agent_console/features/sessions/bot_badge.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('a_bot_colour_is_read_only_as_rrggbb', () {
    expect(botColour('#5b8def'), const Color(0xFF5B8DEF));
    expect(botColour('5b8def'), isNull);
    expect(botColour('#zzzzzz'), isNull);
    expect(botColour(null), isNull);
  });

  test('the_badge_shows_the_avatar_else_two_letters_of_the_title', () {
    expect(botInitials(const BotBadge(name: 'assistant', avatar: '🌤')), '🌤');
    expect(botInitials(const BotBadge(name: 'assistant', title: 'Mira')), 'MI');
    expect(botInitials(const BotBadge(name: 'assistant')), 'AS');
  });
}
