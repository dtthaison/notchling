import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:connectivity_plus/connectivity_plus.dart';
import 'package:crypto/crypto.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:path_provider/path_provider.dart';

import '../../app/theme/tokens.dart';
import '../../core/net/bridge_client.dart';
import '../../core/protocol/json.dart';
import '../../core/protocol/models.dart';
import '../../l10n/app_localizations.dart';
import '../connection/connection.dart';

const int mediaChunkBytes = 256 * 1024;
const int mobileAskBytes = 20 * 1000 * 1000;
const int mediaThumbSize = 256;

bool askBeforeDownload(MediaRef ref, {required bool onMobileData}) =>
    onMobileData && ref.size > mobileAskBytes;

bool opensOnPhone(MediaRef ref) => ref.kind == 'image';

String mediaSize(int bytes) {
  const List<String> units = <String>['B', 'KB', 'MB', 'GB'];
  double n = bytes.toDouble();
  int unit = 0;
  while (n >= 1000 && unit < units.length - 1) {
    n /= 1000;
    unit += 1;
  }
  return <String>[unit == 0 ? bytes.toString() : n.toStringAsFixed(1), units[unit]].join(' ');
}

String mediaFileName(MediaRef ref) {
  final String base = (ref.name.isEmpty ? ref.id : ref.name).split(RegExp(r'[/\\]')).last;
  final String clean = base.replaceAll(RegExp('[^A-Za-z0-9._\\x20-]'), '_').trim();
  return clean.isEmpty || clean.startsWith('.') ? 'media-${ref.id}' : clean;
}

class MediaHashMismatch implements Exception {
  const MediaHashMismatch();
}

class MediaBroken implements Exception {
  const MediaBroken();
}

typedef MediaPart = Future<Map<String, Object?>> Function(
  int offset,
  int length,
);

Future<List<int>> fetchMedia(
  MediaPart read, {
  List<int> have = const <int>[],
  int maxParts = 4096,
  void Function(List<int> bytes)? onPart,
}) async {
  final List<int> bytes = List<int>.of(have);
  String? sha;
  for (int part = 0; part < maxParts; part++) {
    final Map<String, Object?> chunk = await read(bytes.length, mediaChunkBytes);
    final Object? data = chunk['data'];
    if (data is! String) {
      throw const MediaBroken();
    }
    if (chunk['offset'] is int && chunk['offset'] != bytes.length) {
      throw const MediaBroken();
    }
    bytes.addAll(base64.decode(data));
    onPart?.call(bytes);
    sha = chunk['sha256'] is String ? chunk['sha256']! as String : sha;
    if (chunk['eof'] == true) {
      if (sha != null && sha256.convert(bytes).toString() != sha) {
        throw const MediaHashMismatch();
      }
      return bytes;
    }
  }
  throw const MediaBroken();
}

extension MediaApi on BridgeClient {
  Future<Json> mediaGet(String bot, String mediaId, {required int offset, required int length}) =>
      request('media.get', <String, Object?>{
        'bot': bot,
        'mediaId': mediaId,
        'offset': offset,
        'length': length,
      }, const Duration(seconds: 30));

  Future<Uint8List> mediaThumb(String bot, String mediaId) async {
    final Json data = await request('media.thumb', <String, Object?>{
      'bot': bot,
      'mediaId': mediaId,
      'size': mediaThumbSize,
    });
    final Object? b = data['data'];
    if (b is! String) throw const BridgeException('invalid', '');
    return base64.decode(b);
  }
}

class MediaDownloads {
  MediaDownloads(this._client, {this.thumbLimit = 64});
  final BridgeClient? Function() _client;
  final int thumbLimit;

  final Map<String, List<int>> _partial = <String, List<int>>{};
  final Map<String, Uint8List> _thumbs = <String, Uint8List>{};
  final Map<String, Future<Uint8List>> _inFlight = <String, Future<Uint8List>>{};

  static String key(MediaRef m) => <String>[m.bot ?? '', m.id].join('/');

  int held(MediaRef m) => _partial[key(m)]?.length ?? 0;

  BridgeClient _connected() {
    final BridgeClient? client = _client();
    if (client == null || !client.isConnected) throw const BridgeException('disconnected', '');
    return client;
  }

  Future<Uint8List> get(MediaRef m) {
    final String k = key(m);
    return _inFlight[k] ??= Future<Uint8List>(() {
      final String? bot = m.bot;
      if (bot == null) throw const BridgeException('invalid', '');
      final BridgeClient client = _connected();
      return download(m, (int offset, int length) => client.mediaGet(bot, m.id, offset: offset, length: length));
    }).whenComplete(() => _inFlight.remove(k));
  }

  Future<Uint8List> download(MediaRef m, MediaPart read) async {
    final String k = key(m);
    try {
      final List<int> bytes = await fetchMedia(
        read,
        have: _partial[k] ?? const <int>[],
        onPart: (List<int> got) => _partial[k] = got,
      );
      _partial.remove(k);
      return Uint8List.fromList(bytes);
    } on MediaHashMismatch {
      _partial.remove(k);
      rethrow;
    }
  }

  Future<Uint8List?> thumb(MediaRef m) async {
    final String? bot = m.bot;
    if (bot == null || m.thumbId == null) return null;
    final String k = key(m);
    final Uint8List? hit = _thumbs[k];
    if (hit != null) return hit;
    final Uint8List bytes = await _connected().mediaThumb(bot, m.id);
    _thumbs[k] = bytes;
    while (_thumbs.length > thumbLimit) {
      _thumbs.remove(_thumbs.keys.first);
    }
    return bytes;
  }
}

final Provider<MediaDownloads> mediaDownloadsProvider =
    Provider<MediaDownloads>((Ref ref) => MediaDownloads(() => ref.read(bridgeClientProvider)));

final Provider<Future<bool> Function()> onMobileDataProvider = Provider<Future<bool> Function()>(
  (Ref ref) => () async {
    final List<ConnectivityResult> on = await Connectivity().checkConnectivity();
    return on.contains(ConnectivityResult.mobile) &&
        !on.contains(ConnectivityResult.wifi) &&
        !on.contains(ConnectivityResult.ethernet);
  },
);

class MediaTiles extends StatelessWidget {
  const MediaTiles({super.key, required this.media, this.alignEnd = false});

  final List<MediaRef> media;
  final bool alignEnd;

  @override
  Widget build(BuildContext context) {
    if (media.isEmpty) {
      return const SizedBox.shrink();
    }
    return Padding(
      padding: const EdgeInsets.only(top: Space.sm),
      child: Wrap(
        alignment: alignEnd ? WrapAlignment.end : WrapAlignment.start,
        spacing: Space.sm,
        runSpacing: Space.sm,
        children: <Widget>[
          for (final MediaRef m in media) MediaTile(key: ValueKey<String>(MediaDownloads.key(m)), media: m),
        ],
      ),
    );
  }
}

enum MediaLoad { idle, loading, failed }

class MediaTile extends ConsumerStatefulWidget {
  const MediaTile({super.key, required this.media});

  final MediaRef media;

  @override
  ConsumerState<MediaTile> createState() => _MediaTileState();
}

class _MediaTileState extends ConsumerState<MediaTile> {
  Uint8List? _thumb;
  MediaLoad _phase = MediaLoad.idle;

  static const double _thumbSide = 40;

  @override
  void initState() {
    super.initState();
    unawaited(_loadThumb());
  }

  Future<void> _loadThumb() async {
    try {
      final Uint8List? bytes = await ref.read(mediaDownloadsProvider).thumb(widget.media);
      if (mounted && bytes != null) setState(() => _thumb = bytes);
    } on Exception catch (error) {
      debugPrint('MediaTile(${widget.media.id}) thumb: $error');
    }
  }

  Future<void> _open() async {
    final MediaRef m = widget.media;
    if (m.bot == null || _phase == MediaLoad.loading) return;
    final AppL10n l = AppL10n.of(context);
    final ScaffoldMessengerState? messenger = ScaffoldMessenger.maybeOf(context);
    final NavigatorState navigator = Navigator.of(context);
    final bool mobile = await ref.read(onMobileDataProvider)();
    if (!mounted) return;
    if (askBeforeDownload(m, onMobileData: mobile)) {
      final bool? go = await showDialog<bool>(
        context: context,
        builder: (BuildContext context) => AlertDialog(
          content: Text(l.chatMediaMobileAsk(mediaSize(m.size))),
          actions: <Widget>[
            TextButton(onPressed: () => Navigator.of(context).pop(false), child: Text(l.chatMediaNotNow)),
            TextButton(onPressed: () => Navigator.of(context).pop(true), child: Text(l.chatMediaDownload)),
          ],
        ),
      );
      if (go != true || !mounted) return;
    }
    setState(() => _phase = MediaLoad.loading);
    try {
      final Uint8List bytes = await ref.read(mediaDownloadsProvider).get(m);
      if (!mounted) return;
      setState(() => _phase = MediaLoad.idle);
      if (opensOnPhone(m)) {
        unawaited(navigator.push(MaterialPageRoute<void>(
          fullscreenDialog: true,
          builder: (_) => MediaViewer(media: m, bytes: bytes),
        )));
        return;
      }
      final String root = (await getApplicationDocumentsDirectory()).path;
      final Directory dir = Directory(<String>[root, 'media'].join('/'));
      await dir.create(recursive: true);
      final String name = mediaFileName(m);
      await File(<String>[dir.path, name].join('/')).writeAsBytes(bytes, flush: true);
      messenger?.showSnackBar(SnackBar(content: Text(l.chatMediaSaved(name))));
    } on MediaHashMismatch {
      if (mounted) setState(() => _phase = MediaLoad.failed);
      messenger?.showSnackBar(SnackBar(content: Text(l.chatMediaHashFailed)));
    } on Exception catch (error) {
      debugPrint('MediaTile(${m.id}): $error');
      if (mounted) setState(() => _phase = MediaLoad.failed);
    }
  }

  IconData get _icon => switch (widget.media.kind) {
        'image' => Icons.image_outlined,
        'video' => Icons.movie_outlined,
        'audio' => Icons.audiotrack_outlined,
        _ => Icons.description_outlined,
      };

  @override
  Widget build(BuildContext context) {
    final AppL10n l = AppL10n.of(context);
    final Kit kit = Kit.of(context);
    final MediaRef m = widget.media;
    final Uint8List? thumb = _thumb;
    final Widget lead = switch (_phase) {
      MediaLoad.loading => const SizedBox(
          width: 18,
          height: 18,
          child: CircularProgressIndicator(strokeWidth: 2),
        ),
      _ when thumb != null => ClipRRect(
          borderRadius: BorderRadius.circular(Radii.md),
          child: Image.memory(thumb, width: _thumbSide, height: _thumbSide, fit: BoxFit.cover, gaplessPlayback: true),
        ),
      _ => Icon(_icon, size: 20, color: kit.textMuted),
    };
    return Semantics(
      button: true,
      label: l.chatMediaOpen(m.name.isEmpty ? m.id : m.name),
      child: InkWell(
        borderRadius: BorderRadius.circular(Radii.bubble),
        onTap: m.bot == null ? null : () => unawaited(_open()),
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: Space.md, vertical: Space.sm),
          decoration: BoxDecoration(
            color: kit.raised,
            borderRadius: BorderRadius.circular(Radii.bubble),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: <Widget>[
              SizedBox(width: _thumbSide, height: _thumbSide, child: Center(child: lead)),
              const SizedBox(width: Space.sm),
              Flexible(
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: <Widget>[
                    Text(
                      <String>[
                        m.name.isEmpty ? m.id : m.name,
                        m.kind,
                        mediaSize(m.size),
                        if (m.aiGenerated) l.chatMediaAi,
                      ].join(' · '),
                      style: kit.labelSm,
                    ),
                    if (_phase == MediaLoad.failed) Text(l.chatMediaFailed, style: kit.labelSm),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class MediaViewer extends StatelessWidget {
  const MediaViewer({super.key, required this.media, required this.bytes});

  final MediaRef media;
  final Uint8List bytes;

  @override
  Widget build(BuildContext context) {
    final AppL10n l = AppL10n.of(context);
    return Scaffold(
      backgroundColor: Colors.black,
      appBar: AppBar(
        backgroundColor: Colors.black,
        foregroundColor: Colors.white,
        automaticallyImplyLeading: false,
        title: Text(mediaFileName(media)),
        actions: <Widget>[
          IconButton(
            tooltip: l.chatPictureClose,
            icon: const Icon(Icons.close),
            onPressed: () => Navigator.of(context).pop(),
          ),
        ],
      ),
      body: InteractiveViewer(
        maxScale: 6,
        child: Center(child: Image.memory(bytes, gaplessPlayback: true)),
      ),
    );
  }
}
