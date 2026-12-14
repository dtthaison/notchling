import '../../core/protocol/bots_models.dart';
import '../../l10n/app_localizations.dart';

String verdictOutcomeWord(AppL10n l10n, String outcome) => switch (outcome) {
  'duplicate' => l10n.inboxVerdictOutcomeDuplicate,
  'reproduced' => l10n.inboxVerdictOutcomeReproduced,
  'not_reproduced' => l10n.inboxVerdictOutcomeNotReproduced,
  'needs_details' => l10n.inboxVerdictOutcomeNeedsDetails,
  'fits' => l10n.inboxVerdictOutcomeFits,
  'no_fit' => l10n.inboxVerdictOutcomeNoFit,
  _ => outcome,
};

List<String> verdictLines(AppL10n l10n, VerdictCard verdict) => <String>[
  if (verdict.repo != null && verdict.number != null)
    l10n.inboxVerdictIssue(verdict.repo!, verdict.number!.toString()),
  if (verdict.outcome != null)
    l10n.inboxVerdictOutcome(verdictOutcomeWord(l10n, verdict.outcome!)),
  if (verdict.trust == 'collaborator') l10n.inboxVerdictTrustCollaborator,
  if (verdict.trust == 'stranger') l10n.inboxVerdictTrustStranger,
  if (verdict.confidence == 'high') l10n.inboxVerdictConfidenceHigh,
  if (verdict.confidence == 'low') l10n.inboxVerdictConfidenceLow,
  if (verdict.closes)
    l10n.inboxVerdictCloses
  else if (verdict.status != null)
    l10n.inboxVerdictStatus(verdict.status!)
  else
    l10n.inboxVerdictStatusSame,
  if (verdict.label != null) l10n.inboxVerdictLabel(verdict.label!),
];

bool verdictNeedsDetail(AppL10n l10n, VerdictCard? verdict) =>
    verdict == null || verdictLines(l10n, verdict).isEmpty || (verdict.comment ?? '').trim().isEmpty;
