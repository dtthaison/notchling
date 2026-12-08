import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../app/theme/tokens.dart';
import '../../l10n/app_localizations.dart';
import '../sessions/sessions_notifier.dart';

class FolderGoneNotice extends ConsumerWidget {
  const FolderGoneNotice({super.key, required this.sessionId});

  final String sessionId;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final String? cwd = ref.watch(
      sessionsProvider.select((SessionsState s) {
        final session = s.byId(sessionId);
        return session != null && session.folderGone ? session.cwd : null;
      }),
    );
    if (cwd == null) return const SizedBox.shrink();
    final Kit kit = Kit.of(context);
    final String text = AppL10n.of(context).chatFolderGoneNotice(cwd);
    return Semantics(
      liveRegion: true,
      label: text,
      excludeSemantics: true,
      child: Container(
        padding: const EdgeInsets.symmetric(
          horizontal: Space.md,
          vertical: Space.sm,
        ),
        decoration: BoxDecoration(
          color: kit.window,
          border: Border(bottom: BorderSide(color: kit.hairline)),
        ),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Icon(Icons.folder_off_outlined, size: 16, color: kit.danger),
            const SizedBox(width: Space.sm),
            Expanded(child: Text(text, style: kit.bodySm)),
          ],
        ),
      ),
    );
  }
}
