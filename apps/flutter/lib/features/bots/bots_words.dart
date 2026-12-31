import '../../core/protocol/bots_models.dart';
import '../../l10n/app_localizations.dart';

String botGroupWord(AppL10n l10n, String group) => switch (group) {
  'waiting_for_you' => l10n.phoneBotsGroupWaitingForYou,
  'blocked' => l10n.phoneBotsGroupBlocked,
  'review' => l10n.phoneBotsGroupReview,
  'building' => l10n.phoneBotsGroupBuilding,
  'planning' => l10n.phoneBotsGroupPlanning,
  'parked' => l10n.phoneBotsGroupParked,
  'proposed' => l10n.phoneBotsGroupProposed,
  'done' => l10n.phoneBotsGroupDone,
  'closed' => l10n.phoneBotsGroupClosed,
  _ => l10n.phoneBotsGroupQueued,
};

String botStateWord(AppL10n l10n, String state) =>
    botGroupWord(l10n, botGroupOfState(state));

String botActionWord(AppL10n l10n, BotAction action) => switch (action) {
  BotAction.approve => l10n.phoneBotsActionApprove,
  BotAction.reject => l10n.phoneBotsActionReject,
  BotAction.park => l10n.phoneBotsActionPark,
  BotAction.retry => l10n.phoneBotsActionRetry,
  BotAction.stop => l10n.phoneBotsActionStop,
};

String botTaskWord(AppL10n l10n, String? status) => switch (status) {
  'doing' => l10n.phoneBotsTaskDoing,
  'done' => l10n.phoneBotsTaskDone,
  'skipped' => l10n.phoneBotsTaskSkipped,
  _ => l10n.phoneBotsTaskTodo,
};

String botLogLine(AppL10n l10n, BotLogLine line) {
  final String base = (line.from != null && line.to != null)
      ? l10n.phoneBotsLogState(
          botStateWord(l10n, line.from!),
          botStateWord(l10n, line.to!),
        )
      : l10n.phoneBotsLogOther(line.kind ?? '');
  final String? by = line.by;
  return (by == null || by.isEmpty)
      ? base
      : l10n.phoneBotsJoin(base, l10n.phoneBotsLogBy(by));
}

String joinFacts(AppL10n l10n, List<String> facts) => facts.isEmpty
    ? ''
    : facts.reduce((String all, String next) => l10n.phoneBotsJoin(all, next));

String? botStepWord(AppL10n l10n, String? detail) => switch (detail) {
  'writing' => l10n.phoneBotsStepWriting,
  'checking_repro' => l10n.phoneBotsStepCheckingRepro,
  'checking' => l10n.phoneBotsStepChecking,
  'preparing' => l10n.phoneBotsStepPreparing,
  'fixing' => l10n.phoneBotsStepFixing,
  'step_up' => l10n.phoneBotsStepStepUp,
  'reviewing' => l10n.phoneBotsStepReviewing,
  're_reviewing' => l10n.phoneBotsStepReReviewing,
  'publishing' => l10n.phoneBotsStepPublishing,
  'ci' => l10n.phoneBotsStepCi,
  'ready' => l10n.phoneBotsStepReady,
  'limit' => l10n.phoneBotsStepLimit,
  'budget' => l10n.phoneBotsStepBudget,
  'wip' => l10n.phoneBotsStepWip,
  'no_machine' => l10n.phoneBotsStepNoMachine,
  'low_disk' => l10n.phoneBotsStepLowDisk,
  'low_memory' => l10n.phoneBotsStepLowMemory,
  'unsaved' => l10n.phoneBotsStepUnsaved,
  'slow_here' => l10n.phoneBotsStepSlowHere,
  'leftover' => l10n.phoneBotsStepLeftover,
  'vault_off' => l10n.phoneBotsStepVaultOff,
  'needs_network' => l10n.phoneBotsStepNeedsNetwork,
  'ci_red' => l10n.phoneBotsStepCiRed,
  'too_big' => l10n.phoneBotsStepTooBig,
  'protected' => l10n.phoneBotsStepProtected,
  'repro_unclear' => l10n.phoneBotsStepReproUnclear,
  'review_split' => l10n.phoneBotsStepReviewSplit,
  _ => null,
};

String? botRowStepWord(AppL10n l10n, String? detail) =>
    detail == 'limit' ? null : botStepWord(l10n, detail);

String botResultWord(AppL10n l10n, String? result) => switch (result) {
  'pass' => l10n.phoneBotsResultPass,
  'fail' => l10n.phoneBotsResultFail,
  'skip' => l10n.phoneBotsResultSkip,
  'timeout' => l10n.phoneBotsResultTimeout,
  _ => l10n.phoneBotsResultOther,
};

String botVerdictWord(AppL10n l10n, String? verdict) => switch (verdict) {
  'merge' => l10n.phoneBotsVerdictMerge,
  'changes' => l10n.phoneBotsVerdictChanges,
  _ => l10n.phoneBotsVerdictOther,
};

String botCheckKindWord(AppL10n l10n, String? kind) => switch (kind) {
  'repro_main' => l10n.phoneBotsCheckReproMain,
  'repro_branch' => l10n.phoneBotsCheckReproBranch,
  'full' => l10n.phoneBotsCheckFull,
  'docs' => l10n.phoneBotsCheckDocs,
  'flutter' => l10n.phoneBotsCheckFlutter,
  'self_test' => l10n.phoneBotsCheckSelfTest,
  _ => kind ?? '',
};

String botRoleWord(AppL10n l10n, String? role) => switch (role) {
  'test' => l10n.phoneBotsProofRoleTest,
  'fix' => l10n.phoneBotsProofRoleFix,
  'review_fix' => l10n.phoneBotsProofRoleReviewFix,
  'ci_fix' => l10n.phoneBotsProofRoleCiFix,
  _ => role ?? '',
};

String botDuration(AppL10n l10n, int ms) {
  final int total = (ms < 0 ? 0 : ms) ~/ 1000;
  final int minutes = total ~/ 60;
  final int seconds = total % 60;
  return minutes == 0
      ? l10n.phoneBotsDurationSeconds(seconds.toString())
      : l10n.phoneBotsDurationMinutes(minutes.toString(), seconds.toString());
}

String botShortSha(String sha) => sha.length > 10 ? sha.substring(0, 10) : sha;

List<String> botProgressFacts(AppL10n l10n, BotItem item) {
  final BotProgress? progress = item.progress;
  if (progress == null) return const <String>[];
  final BotChecks? checks = item.checks;
  final List<String> counts = <String>[
    if (checks != null && checks.passed > 0)
      l10n.phoneBotsChecksPassed(checks.passed.toString()),
    if (checks != null && checks.failed > 0)
      l10n.phoneBotsChecksFailed(checks.failed.toString()),
    if (checks != null && checks.running > 0)
      l10n.phoneBotsChecksRunning(checks.running.toString()),
  ];
  return <String>[
    if (progress.writerRuns > 0)
      l10n.phoneBotsWriterRuns(
        progress.writerRuns,
        progress.stepUps.toString(),
      ),
    if (progress.fixRounds + progress.reviewRounds + progress.ciRounds > 0)
      l10n.phoneBotsRounds(
        progress.fixRounds.toString(),
        progress.reviewRounds.toString(),
        progress.ciRounds.toString(),
      ),
    if (counts.isNotEmpty) joinFacts(l10n, counts),
    if (progress.checkMs > 0)
      l10n.phoneBotsCheckTime(botDuration(l10n, progress.checkMs)),
    if (progress.head != null && progress.head!.isNotEmpty)
      l10n.phoneBotsHead(botShortSha(progress.head!)),
    if (progress.weekShare != null)
      l10n.phoneBotsWeekShare(
        (progress.weekShare! * 100).round().clamp(0, 100).toString(),
      ),
  ];
}

List<String> botProofLines(AppL10n l10n, BotProof proof) {
  final List<String> lines = <String>[];
  if (proof.commits.isNotEmpty) {
    lines.add(
      l10n.phoneBotsProofCommits(
        proof.commits
            .map(
              (BotProofCommit c) => <String>[
                botRoleWord(l10n, c.role),
                botShortSha(c.sha),
              ].join(' '),
            )
            .join(', '),
      ),
    );
  }
  if (proof.reproMain != null && proof.reproBranch != null) {
    lines.add(
      l10n.phoneBotsProofRepro(
        botResultWord(l10n, proof.reproMain),
        botResultWord(l10n, proof.reproBranch),
      ),
    );
  }
  for (final BotProofCheck check in proof.checks) {
    lines.add(
      l10n.phoneBotsProofCheck(
        botCheckKindWord(l10n, check.kind),
        check.node ?? '',
        botResultWord(l10n, check.result),
        botDuration(l10n, check.ms),
      ),
    );
  }
  if (proof.zoneResult != null) {
    lines.add(l10n.phoneBotsProofZone(botResultWord(l10n, proof.zoneResult)));
  }
  if (proof.protectedFiles.isNotEmpty) {
    lines.add(l10n.phoneBotsProofProtected(proof.protectedFiles.join(', ')));
  }
  if (proof.files != null && proof.lines != null) {
    lines.add(
      l10n.phoneBotsProofScope(proof.files.toString(), proof.lines.toString()),
    );
  }
  if (proof.reviewModel != null && proof.reviewModel!.isNotEmpty) {
    lines.add(
      l10n.phoneBotsProofReview(
        proof.reviewRounds ?? 0,
        proof.reviewModel!,
        botVerdictWord(l10n, proof.reviewVerdict),
      ),
    );
  }
  if (proof.must != null && proof.should != null) {
    lines.add(
      l10n.phoneBotsProofFindings(
        proof.must.toString(),
        proof.should.toString(),
      ),
    );
  }
  if (proof.writerModel != null && proof.writerModel!.isNotEmpty) {
    lines.add(
      l10n.phoneBotsProofWriter(
        proof.writerModel!,
        proof.writerTool ?? '',
        proof.writerEffort ?? '',
      ),
    );
  }
  if (proof.units != null && proof.tokens != null) {
    lines.add(
      l10n.phoneBotsProofCost(
        proof.units!.toStringAsFixed(1),
        proof.tokens.toString(),
      ),
    );
  }
  if (proof.spec != null && proof.spec!.isNotEmpty) {
    lines.add(l10n.phoneBotsProofSpec(botShortSha(proof.spec!)));
  }
  return lines;
}
