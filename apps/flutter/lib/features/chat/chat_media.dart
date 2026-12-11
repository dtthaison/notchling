import 'dart:convert';

import 'package:crypto/crypto.dart';
import 'package:flutter/material.dart';

import '../../app/theme/tokens.dart';
import '../../core/protocol/models.dart';
import '../../l10n/app_localizations.dart';

const int mediaChunkBytes = 256 * 1024;
const int mobileAskBytes = 20 * 1000 * 1000;

bool askBeforeDownload(MediaRef ref, {required bool onMobileData}) =>
    onMobileData && ref.size > mobileAskBytes;

String mediaSize(int bytes) {
  const List<String> units = <String>['B', 'KB', 'MB', 'GB'];
  double n = bytes.toDouble();
  int unit = 0;
  while (n >= 1000 && unit < units.length - 1) {
    n /= 1000;
    unit += 1;
  }
  return unit == 0 ? '$bytes B' : '${n.toStringAsFixed(1)} ${units[unit]}';
}

class MediaHashMismatch implements Exception {
  const MediaHashMismatch();
}

typedef MediaPart = Future<Map<String, Object?>> Function(
  int offset,
  int length,
);

Future<List<int>> fetchMedia(
  MediaPart read, {
  List<int> have = const <int>[],
  int maxParts = 4096,
}) async {
  final List<int> bytes = List<int>.of(have);
  String? sha;
  for (int part = 0; part < maxParts; part++) {
    final Map<String, Object?> chunk = await read(bytes.length, mediaChunkBytes);
    final Object? data = chunk['data'];
    if (data is! String) {
      throw const FormatException('media chunk without data');
    }
    if (chunk['offset'] is int && chunk['offset'] != bytes.length) {
      throw const FormatException('media chunk at the wrong offset');
    }
    bytes.addAll(base64.decode(data));
    sha = chunk['sha256'] is String ? chunk['sha256']! as String : sha;
    if (chunk['eof'] == true) {
      if (sha != null && sha256.convert(bytes).toString() != sha) {
        throw const MediaHashMismatch();
      }
      return bytes;
    }
  }
  throw const FormatException('media download did not end');
}

class MediaTiles extends StatelessWidget {
  const MediaTiles({super.key, required this.media, this.alignEnd = false});

  final List<MediaRef> media;
  final bool alignEnd;

  @override
  Widget build(BuildContext context) {
    if (media.isEmpty) {
      return const SizedBox.shrink();
    }
    final AppL10n l = AppL10n.of(context);
    final Kit kit = Kit.of(context);
    return Padding(
      padding: const EdgeInsets.only(top: Space.sm),
      child: Wrap(
        alignment: alignEnd ? WrapAlignment.end : WrapAlignment.start,
        spacing: Space.sm,
        runSpacing: Space.sm,
        children: <Widget>[
          for (final MediaRef m in media)
            Container(
              padding: const EdgeInsets.symmetric(
                horizontal: Space.md,
                vertical: Space.sm,
              ),
              decoration: BoxDecoration(
                color: kit.raised,
                borderRadius: BorderRadius.circular(Radii.bubble),
              ),
              child: Text(
                <String>[
                  m.name.isEmpty ? m.id : m.name,
                  m.kind,
                  mediaSize(m.size),
                  if (m.aiGenerated) l.chatMediaAi,
                ].join(' · '),
                style: kit.labelSm,
              ),
            ),
        ],
      ),
    );
  }
}
