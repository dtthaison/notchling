import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../core/net/bridge_client.dart';
import '../../core/protocol/bots_models.dart';
import '../connection/connection.dart';
import 'bots_api.dart';

enum BotsPhase { loading, ready, unsupported, error }

class BotsState {
  const BotsState({
    this.phase = BotsPhase.loading,
    this.items = const <BotItem>[],
    this.info = const BotsInfo(),
    this.error,
  });

  final BotsPhase phase;
  final List<BotItem> items;
  final BotsInfo info;
  final BridgeException? error;

  bool get visible =>
      phase == BotsPhase.ready ||
      (phase == BotsPhase.error && items.isNotEmpty);

  int get waiting =>
      info.waiting ??
      items.where((BotItem i) => i.group == 'waiting_for_you').length;

  List<BotItem> inGroup(String group) =>
      items.where((BotItem i) => i.group == group).toList();
}

final NotifierProvider<BotsBoardNotifier, BotsState> botsBoardProvider =
    NotifierProvider<BotsBoardNotifier, BotsState>(BotsBoardNotifier.new);

class BotsBoardNotifier extends Notifier<BotsState> {
  int _generation = 0;

  @override
  BotsState build() {
    final BridgeClient? client = ref.watch(bridgeClientProvider);
    ref.watch(connectedCountProvider);
    _generation++;
    if (client == null) return const BotsState();
    if (client.isConnected) unawaited(_load(client));
    return const BotsState();
  }

  Future<void> _load(BridgeClient client) async {
    final int generation = ++_generation;
    try {
      final ({List<BotItem> items, BotsInfo info}) board = await client
          .workList();
      if (!_current(client, generation)) return;
      state = BotsState(
        phase: BotsPhase.ready,
        items: board.items,
        info: board.info,
      );
    } on BridgeException catch (error) {
      if (!_current(client, generation)) return;
      if (error.code == 'invalid' || error.code == 'not_found') {
        state = const BotsState(phase: BotsPhase.unsupported);
      } else {
        state = BotsState(
          phase: BotsPhase.error,
          items: state.items,
          info: state.info,
          error: error,
        );
      }
    }
  }

  bool _current(BridgeClient client, int generation) =>
      ref.mounted &&
      generation == _generation &&
      identical(ref.read(bridgeClientProvider), client);

  Future<void> refresh() async {
    final BridgeClient? client = ref.read(bridgeClientProvider);
    if (client != null) await _load(client);
  }
}

class BotRoomState {
  const BotRoomState({
    this.loading = true,
    this.room,
    this.outputs = const <BotOutput>[],
    this.loadError,
    this.actionError,
    this.busy = false,
    this.noteSent = false,
    this.proof,
    this.proofFailed = false,
  });

  final BotProof? proof;
  final bool proofFailed;
  final bool loading;
  final BotRoom? room;
  final List<BotOutput> outputs;
  final BridgeException? loadError;
  final BridgeException? actionError;
  final bool busy;
  final bool noteSent;

  BotRoomState copyWith({
    bool? loading,
    BotRoom? room,
    List<BotOutput>? outputs,
    BridgeException? loadError,
    bool clearLoadError = false,
    BridgeException? actionError,
    bool clearActionError = false,
    bool? busy,
    bool? noteSent,
    BotProof? proof,
    bool clearProof = false,
    bool? proofFailed,
  }) => BotRoomState(
    proof: clearProof ? null : (proof ?? this.proof),
    proofFailed: proofFailed ?? this.proofFailed,
    loading: loading ?? this.loading,
    room: room ?? this.room,
    outputs: outputs ?? this.outputs,
    loadError: clearLoadError ? null : (loadError ?? this.loadError),
    actionError: clearActionError ? null : (actionError ?? this.actionError),
    busy: busy ?? this.busy,
    noteSent: noteSent ?? this.noteSent,
  );
}

final botRoomProvider = NotifierProvider.autoDispose
    .family<BotRoomNotifier, BotRoomState, String>(BotRoomNotifier.new);

class BotRoomNotifier extends Notifier<BotRoomState> {
  BotRoomNotifier(this.itemId);
  final String itemId;
  String? _noteKey;
  String? _noteText;
  final Map<String, String> _keys = <String, String>{};

  @override
  BotRoomState build() {
    final BridgeClient? client = ref.watch(bridgeClientProvider);
    if (client == null) return const BotRoomState();
    if (client.isConnected) unawaited(_load(client));
    return const BotRoomState();
  }

  Future<void> _load(BridgeClient client) async {
    try {
      final BotRoom room = await client.workGet(itemId);
      List<BotOutput> outputs = state.outputs;
      try {
        outputs = await client.workOutputs(itemId);
      } on BridgeException catch (_) {
        outputs = state.outputs;
      }
      BotProof? proof;
      bool proofFailed = false;
      if (room.item.proofReady) {
        try {
          proof = await client.workProof(itemId);
        } on BridgeException catch (_) {
          proofFailed = true;
        } on FormatException catch (_) {
          proofFailed = true;
        }
      }
      if (!ref.mounted) return;
      state = state.copyWith(
        loading: false,
        room: room,
        outputs: outputs,
        proof: proof,
        clearProof: proof == null,
        proofFailed: proofFailed,
        clearLoadError: true,
      );
    } on BridgeException catch (error) {
      if (!ref.mounted) return;
      state = state.copyWith(loading: false, loadError: error);
    }
  }

  Future<void> refresh() async {
    final BridgeClient? client = ref.read(bridgeClientProvider);
    if (client != null) await _load(client);
  }

  Future<bool> steer(String raw) async {
    final String text = raw.trim();
    final BridgeClient? client = ref.read(bridgeClientProvider);
    if (client == null || text.isEmpty || state.busy) return false;
    if (text != _noteText) {
      _noteText = text;
      _noteKey = freshBotKey();
    }
    state = state.copyWith(busy: true, clearActionError: true, noteSent: false);
    try {
      await client.workSteer(itemId, text, key: _noteKey!);
    } on BridgeException catch (error) {
      if (!ref.mounted) return false;
      state = state.copyWith(busy: false, actionError: error);
      return false;
    }
    _noteText = null;
    _noteKey = null;
    if (!ref.mounted) return true;
    state = state.copyWith(busy: false, noteSent: true);
    await _load(client);
    return true;
  }

  Future<bool> act(BotAction action) async {
    final BridgeClient? client = ref.read(bridgeClientProvider);
    if (client == null || state.busy) return false;
    final String key = _keys.putIfAbsent(action.name, freshBotKey);
    state = state.copyWith(busy: true, clearActionError: true, noteSent: false);
    try {
      if (action.isDecision) {
        await client.workDecide(itemId, action, key: key);
      } else {
        await client.workStop(itemId, key: key);
      }
    } on BridgeException catch (error) {
      if (!ref.mounted) return false;
      state = state.copyWith(busy: false, actionError: error);
      return false;
    }
    _keys.remove(action.name);
    if (!ref.mounted) return true;
    state = state.copyWith(busy: false);
    await _load(client);
    if (ref.mounted) unawaited(ref.read(botsBoardProvider.notifier).refresh());
    return true;
  }
}
