import 'dart:convert';

import 'package:crypto/crypto.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:agent_console/core/protocol/models.dart';
import 'package:agent_console/features/chat/chat_media.dart';

MediaPart server(List<int> file, {String? sha, List<int>? asked}) =>
    (int offset, int length) async {
      asked?.add(offset);
      final int end = (offset + 4).clamp(0, file.length);
      return <String, Object?>{
        'offset': offset,
        'data': base64.encode(file.sublist(offset, end)),
        'total': file.length,
        'sha256': sha ?? sha256.convert(file).toString(),
        'eof': end >= file.length,
      };
    };

void main() {
  final List<int> file = utf8.encode('hello media file');

  test('a download reads every part and checks the hash', () async {
    final List<int> asked = <int>[];
    expect(await fetchMedia(server(file, asked: asked)), file);
    expect(asked, <int>[0, 4, 8, 12]);
  });

  test('a download resumes from the bytes it already holds', () async {
    final List<int> asked = <int>[];
    final List<int> got = await fetchMedia(
      server(file, asked: asked),
      have: file.sublist(0, 8),
    );
    expect(got, file);
    expect(asked, <int>[8, 12]);
  });

  test('bytes that do not match the hash are refused', () async {
    await expectLater(
      fetchMedia(server(file, sha: sha256.convert(<int>[1]).toString())),
      throwsA(isA<MediaHashMismatch>()),
    );
  });

  test('a big file asks first on mobile data only', () {
    const MediaRef big = MediaRef(
      id: 'm1',
      kind: 'video',
      mime: 'video/mp4',
      size: 24000000,
      name: 'clip.mp4',
    );
    expect(askBeforeDownload(big, onMobileData: true), isTrue);
    expect(askBeforeDownload(big, onMobileData: false), isFalse);
    expect(mediaSize(24000000), '24.0 MB');
  });

  test('a message reads its media and an older one has none', () {
    final ChatMessage m = ChatMessage.fromJson(<String, Object?>{
      'id': 'x',
      'role': 'user',
      'text': 'look',
      'time': 0,
      'media': <Object?>[
        <String, Object?>{
          'id': 'm1',
          'kind': 'image',
          'mime': 'image/png',
          'size': 10,
          'name': 'a.png',
          'bot': 'assistant',
          'aiGenerated': true,
        },
      ],
    });
    expect(m.media.single.bot, 'assistant');
    expect(m.media.single.aiGenerated, isTrue);
    expect(m.toJson()['media'], isA<List<Object?>>());
    final ChatMessage old = ChatMessage.fromJson(<String, Object?>{
      'id': 'y',
      'role': 'user',
      'text': 'look',
      'time': 0,
    });
    expect(old.media, isEmpty);
  });
}
