import 'package:flutter/material.dart';

import '../../app/theme/tokens.dart';
import '../../core/protocol/models.dart';

Color? botColour(String? raw) {
  if (raw == null || raw.length != 7 || !raw.startsWith('#')) {
    return null;
  }
  final int? value = int.tryParse(raw.substring(1), radix: 16);
  return value == null ? null : Color(0xFF000000 | value);
}

String botInitials(BotBadge bot) {
  final String? avatar = bot.avatar?.trim();
  if (avatar != null && avatar.isNotEmpty) {
    return avatar;
  }
  final String name = (bot.title ?? bot.name).trim();
  if (name.isEmpty) {
    return '';
  }
  return name.characters.take(2).toString().toUpperCase();
}

class BotBadgeSlot extends StatelessWidget {
  const BotBadgeSlot({super.key, required this.bot});

  final BotBadge bot;

  @override
  Widget build(BuildContext context) {
    final Kit kit = Kit.of(context);
    final Color fill = botColour(bot.colour) ?? kit.textMuted;
    final Color ink =
        ThemeData.estimateBrightnessForColor(fill) == Brightness.dark
        ? Colors.white
        : Colors.black;
    return Padding(
      padding: const EdgeInsets.only(right: 6),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: <Widget>[
          Container(
            key: const ValueKey<String>('bot-avatar'),
            width: 16,
            height: 16,
            alignment: Alignment.center,
            decoration: BoxDecoration(color: fill, shape: BoxShape.circle),
            child: Text(
              botInitials(bot),
              maxLines: 1,
              style: kit.meta.copyWith(fontSize: 8, color: ink, height: 1),
            ),
          ),
          const SizedBox(width: 4),
          ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 120),
            child: Text(
              bot.title ?? bot.name,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: kit.meta,
            ),
          ),
          if (bot.paused) ...<Widget>[
            const SizedBox(width: 4),
            Icon(Icons.pause_circle_outline, size: 13, color: kit.textMuted),
          ],
        ],
      ),
    );
  }
}
