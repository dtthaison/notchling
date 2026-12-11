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

  test('a stopped download goes on from where it stopped', () async {
    const MediaRef m = MediaRef(
      id: 'm1',
      kind: 'audio',
      mime: 'audio/mpeg',
      size: 16,
      name: 'a.mp3',
      bot: 'assistant',
    );
    final MediaDownloads downloads = MediaDownloads(() => null);
    final List<int> asked = <int>[];
    final MediaPart whole = server(file, asked: asked);
    bool dropped = false;
    Future<Map<String, Object?>> flaky(int offset, int length) {
      if (offset == 8 && !dropped) {
        dropped = true;
        throw const FormatException('dropped');
      }
      return whole(offset, length);
    }

    await expectLater(downloads.download(m, flaky), throwsA(isA<FormatException>()));
    expect(downloads.held(m), 8);
    expect(await downloads.download(m, flaky), file);
    expect(asked, <int>[0, 4, 8, 12]);
    expect(downloads.held(m), 0);
  });

  test('a bad hash drops the held bytes so the next try starts over', () async {
    const MediaRef m = MediaRef(id: 'm2', kind: 'image', mime: 'image/png', size: 16, name: 'b.png', bot: 'assistant');
    final MediaDownloads downloads = MediaDownloads(() => null);
    await expectLater(
      downloads.download(m, server(file, sha: sha256.convert(<int>[1]).toString())),
      throwsA(isA<MediaHashMismatch>()),
    );
    expect(downloads.held(m), 0);
  });

  test('a saved file gets a safe name and only pictures open on the phone', () {
    const MediaRef evil = MediaRef(id: 'm3', kind: 'document', mime: 'application/pdf', size: 1, name: '../../etc/pass wd?.pdf');
    expect(mediaFileName(evil), 'pass wd_.pdf');
    const MediaRef dot = MediaRef(id: 'm4', kind: 'document', mime: 'text/plain', size: 1, name: '.hidden');
    expect(mediaFileName(dot), 'media-m4');
    expect(opensOnPhone(evil), isFalse);
    expect(opensOnPhone(const MediaRef(id: 'm5', kind: 'image', mime: 'image/png', size: 1, name: '')), isTrue);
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
