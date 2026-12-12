import '../../core/net/bridge_client.dart';
import '../../core/net/command_key.dart';
import '../../core/protocol/bots_models.dart';
import '../../core/protocol/json.dart';
import '../bots/bot_actions.dart';

extension BotsApi on BridgeClient {
  Future<({List<BotItem> items, BotsInfo info})> workList() async {
    final Json data = await request('work.list', <String, Object?>{
      'limit': 200,
    });
    return (
      items: parseBotList(data['items'], BotItem.fromJson),
      info: BotsInfo.fromJson(data['bots']),
    );
  }

  Future<BotRoom> workGet(String itemId) async => BotRoom.fromJson(
    await request('work.get', <String, Object?>{
      'itemId': itemId,
      'limit': 100,
    }),
  );

  Future<BotProof> workProof(String itemId) async {
    final Json data = await request('work.proof', <String, Object?>{
      'itemId': itemId,
    });
    return BotProof.fromJson(data.object('proof'));
  }

  Future<List<BotOutput>> workOutputs(String itemId) async {
    final Json data = await request('work.outputs', <String, Object?>{
      'itemId': itemId,
    });
    return parseBotList(data['outputs'], BotOutput.fromJson);
  }

  Future<({String text, bool truncated})> outputGet(String outputId) async {
    final Json data = await request('output.get', <String, Object?>{
      'outputId': outputId,
    });
    return (
      text: data.strOrNull('text') ?? '',
      truncated: data.boolean('truncated'),
    );
  }

  Future<void> workSteer(
    String itemId,
    String text, {
    required String key,
  }) async {
    await request('work.steer', <String, Object?>{
      'itemId': itemId,
      'text': text,
      'key': key,
    }, const Duration(seconds: 30));
  }

  Future<String?> workDecide(
    String itemId,
    BotAction action, {
    required String key,
  }) async {
    final Json data = await request('work.decide', <String, Object?>{
      'itemId': itemId,
      'action': action.name,
      'key': key,
    }, const Duration(seconds: 30));
    return data.strOrNull('state');
  }

  Future<int> workStop(String itemId, {required String key}) async {
    final Json data = await request('work.stop', <String, Object?>{
      'itemId': itemId,
      'key': key,
    }, const Duration(seconds: 30));
    return data.integer('stopped', orElse: 0);
  }

  Future<int> botsStopAll({required String key}) async {
    final Json data = await request('bots.stopAll', <String, Object?>{
      'key': key,
    }, const Duration(seconds: 30));
    return data.integer('stopped', orElse: 0);
  }

  Future<Json> botsActions(String bot) async =>
      request('bots.actions', <String, Object?>{'bot': bot});

  Future<Json> botsActionDecide(
    String bot,
    String actionId,
    String answer, {
    Json? payload,
    String? expectedSha256,
  }) async {
    if (!phoneAnswers.contains(answer)) {
      throw ArgumentError.value(answer, 'answer');
    }
    return request('bots.actionDecide', <String, Object?>{
      'bot': bot,
      'actionId': actionId,
      'answer': answer,
      'payload': ?payload,
      'expectedSha256': ?expectedSha256,
    }, const Duration(seconds: 30));
  }

  Future<Json> botsMemory(String bot) async =>
      request('bots.memory', <String, Object?>{'bot': bot});

  Future<Json> botsSecrets(String bot) async =>
      request('bots.secrets', <String, Object?>{'bot': bot});

  Future<int> botsSecretsRevoke(
    String bot,
    String entry, {
    required String key,
  }) async {
    final Json data = await request('bots.secrets.revoke', <String, Object?>{
      'bot': bot,
      'entry': entry,
      'key': key,
    }, const Duration(seconds: 30));
    return data.integer('revoked', orElse: 0);
  }

  Future<Json> botsJournal(String bot, {String? day}) async =>
      request('bots.journal', <String, Object?>{'bot': bot, 'day': ?day});
}

String freshBotKey() => newCommandKey();
