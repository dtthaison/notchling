import '../../core/protocol/bots_models.dart';
import '../../l10n/app_localizations.dart';

const int grantShown = 8;

String _list(AppL10n l10n, List<String> values) {
  final String shown = values.take(grantShown).join(', ');
  final int more = values.length - grantShown;
  return more > 0 ? l10n.inboxGrantMore(shown, more.toString()) : shown;
}

String _publishWord(AppL10n l10n, String action) => switch (action) {
  'push' => l10n.inboxGrantPublishPush,
  'draft_pr' => l10n.inboxGrantPublishDraftPr,
  'ready' => l10n.inboxGrantPublishReady,
  'issue' => l10n.inboxGrantPublishIssue,
  'child' => l10n.inboxGrantPublishChild,
  'label' => l10n.inboxGrantPublishLabel,
  'unlabel' => l10n.inboxGrantPublishUnlabel,
  'comment' => l10n.inboxGrantPublishComment,
  _ => action,
};

List<String> grantLines(
  AppL10n l10n,
  GrantCard grant, {
  required String Function(int ms) date,
}) {
  final List<String> publish = grant.publish
      .map((String a) => _publishWord(l10n, a))
      .toList();
  return <String>[
    if (grant.project != null) l10n.inboxGrantProject(grant.project!),
    if (grant.bot != null) l10n.inboxGrantBot(grant.bot!),
    grant.tools.isEmpty
        ? l10n.inboxGrantNoTools
        : l10n.inboxGrantTools(_list(l10n, grant.tools)),
    grant.paths.isEmpty
        ? l10n.inboxGrantNoPaths
        : l10n.inboxGrantPaths(_list(l10n, grant.paths)),
    grant.commands.isEmpty
        ? l10n.inboxGrantNoCommands
        : l10n.inboxGrantCommands(_list(l10n, grant.commands)),
    grant.network ? l10n.inboxGrantNetwork : l10n.inboxGrantNoNetwork,
    publish.isEmpty
        ? l10n.inboxGrantNoPublish
        : l10n.inboxGrantPublish(_list(l10n, publish)),
    grant.checks ? l10n.inboxGrantChecks : l10n.inboxGrantNoChecks,
    if (grant.writer != null)
      l10n.inboxGrantWriter(
        grant.writer!.model,
        grant.writer!.tool,
        grant.writer!.effort,
      ),
    if (grant.stepUp != null)
      l10n.inboxGrantStepUp(
        grant.stepUp!.model,
        grant.stepUp!.tool,
        grant.stepUp!.effort,
      ),
    if (grant.expiresAt != null) l10n.inboxGrantEnds(date(grant.expiresAt!)),
  ];
}
