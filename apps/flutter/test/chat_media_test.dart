import 'dart:async';
import 'dart:convert';
import 'dart:io';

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

  late Directory tmp;
  setUp(() => tmp = Directory.systemTemp.createTempSync('media-test'));
  tearDown(() => tmp.deleteSync(recursive: true));
  File partIn(Directory d) => File(<String>[d.path, 'x.part'].join('/'));

  test('a download writes every part to a file, reports progress and checks the hash', () async {
    final List<int> asked = <int>[];
    final List<int> seen = <int>[];
    final File done = await fetchMediaToFile(
      server(file, asked: asked),
      partIn(tmp),
      size: file.length,
      onProgress: (int got, int total) {
        expect(total, file.length);
        seen.add(got);
      },
    );
    expect(done.readAsBytesSync(), file);
    expect(asked, <int>[0, 4, 8, 12]);
    expect(seen, <int>[4, 8, 12, 16]);
  });

  test('a download resumes from the bytes already in its file', () async {
    final List<int> asked = <int>[];
    partIn(tmp).writeAsBytesSync(file.sublist(0, 8));
    final File done = await fetchMediaToFile(server(file, asked: asked), partIn(tmp), size: file.length);
    expect(done.readAsBytesSync(), file);
    expect(asked, <int>[8, 12]);
  });

  test('bytes that do not match the hash are refused', () async {
    await expectLater(
      fetchMediaToFile(server(file, sha: sha256.convert(<int>[1]).toString()), partIn(tmp), size: file.length),
      throwsA(isA<MediaHashMismatch>()),
    );
  });

  test('a file bigger than its size, a wrong total or a part that brings nothing is refused', () async {
    await expectLater(
      fetchMediaToFile(server(file), partIn(tmp), size: 10),
      throwsA(isA<MediaBroken>()),
    );
    expect(partIn(tmp).lengthSync(), lessThanOrEqualTo(10));
    partIn(tmp).deleteSync();
    Future<Map<String, Object?>> lying(int offset, int length) async =>
        <String, Object?>{'offset': offset, 'data': base64.encode(<int>[1]), 'total': 99, 'eof': false};
    await expectLater(fetchMediaToFile(lying, partIn(tmp), size: 16), throwsA(isA<MediaBroken>()));
    partIn(tmp).deleteSync();
    Future<Map<String, Object?>> stuck(int offset, int length) async =>
        <String, Object?>{'offset': offset, 'data': '', 'total': 16, 'eof': false};
    await expectLater(fetchMediaToFile(stuck, partIn(tmp), size: 16), throwsA(isA<MediaBroken>()));
    partIn(tmp).deleteSync();
    Future<Map<String, Object?>> short(int offset, int length) async =>
        <String, Object?>{'offset': offset, 'data': base64.encode(<int>[1]), 'total': 16, 'eof': true};
    await expectLater(fetchMediaToFile(short, partIn(tmp), size: 16), throwsA(isA<MediaBroken>()));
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
    final MediaDownloads downloads = MediaDownloads(() => null, parts: () async => tmp);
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
    expect(await downloads.held(m), 8);
    final File done = await downloads.download(m, flaky);
    expect(done.readAsBytesSync(), file);
    expect(asked, <int>[0, 4, 8, 12]);
    await downloads.release(m, done: done);
    expect(await downloads.held(m), 0);
  });

  test('two tiles share one download and the file stays until both let go', () async {
    const MediaRef m = MediaRef(id: 'm7', kind: 'image', mime: 'image/png', size: 16, name: 'a.png', bot: 'assistant');
    final MediaDownloads downloads = MediaDownloads(() => null, parts: () async => tmp);
    final List<int> asked = <int>[];
    final Future<File> one = downloads.fetch(m, server(file, asked: asked));
    final Future<File> two = downloads.fetch(m, server(file, asked: asked));
    final File a = await one;
    final File b = await two;
    expect(a.path, b.path);
    expect(asked, <int>[0, 4, 8, 12]);
    await downloads.release(m, done: a);
    expect(b.readAsBytesSync(), file);
    await downloads.release(m, done: b);
    expect(b.existsSync(), isFalse);
  });

  test('a stopped download keeps its part until it is a day old', () async {
    const MediaRef m = MediaRef(id: 'm8', kind: 'audio', mime: 'audio/mpeg', size: 16, name: 'a.mp3', bot: 'assistant');
    final MediaDownloads downloads = MediaDownloads(() => null, parts: () async => tmp);
    final File part = await downloads.partFile(m);
    part.writeAsBytesSync(file.sublist(0, 4));
    final File other = File(<String>[tmp.path, 'notes.txt'].join('/'))..writeAsStringSync('x');
    expect(await downloads.cleanParts(now: DateTime.now().add(const Duration(hours: 1))), 0);
    expect(part.existsSync(), isTrue);
    final Future<File> going = downloads.fetch(m, (int offset, int length) => Completer<Map<String, Object?>>().future);
    expect(await downloads.cleanParts(now: DateTime.now().add(const Duration(days: 2))), 0);
    expect(part.existsSync(), isTrue);
    await downloads.release(m);
    expect(await downloads.cleanParts(now: DateTime.now().add(const Duration(days: 2))), 1);
    expect(part.existsSync(), isFalse);
    expect(other.existsSync(), isTrue);
    unawaited(going.then((File _) {}, onError: (Object _) {}));
  });

  test('a bad hash or a broken part drops the file so the next try starts over', () async {
    const MediaRef m = MediaRef(id: 'm2', kind: 'image', mime: 'image/png', size: 16, name: 'b.png', bot: 'assistant');
    final MediaDownloads downloads = MediaDownloads(() => null, parts: () async => tmp);
    await expectLater(
      downloads.download(m, server(file, sha: sha256.convert(<int>[1]).toString())),
      throwsA(isA<MediaHashMismatch>()),
    );
    expect(await downloads.held(m), 0);
    const MediaRef small = MediaRef(id: 'm3', kind: 'image', mime: 'image/png', size: 6, name: 'c.png', bot: 'assistant');
    await expectLater(downloads.download(small, server(file)), throwsA(isA<MediaBroken>()));
    expect(await downloads.held(small), 0);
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
