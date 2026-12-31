// ignore: unused_import
import 'package:intl/intl.dart' as intl;
import 'app_localizations.dart';

// ignore_for_file: type=lint

/// The translations for English (`en`).
class AppL10nEn extends AppL10n {
  AppL10nEn([String locale = 'en']) : super(locale);

  @override
  String get appCancel => 'Cancel';

  @override
  String appCannotVerifyNodes(String names) {
    return 'Not connecting to $names: the phone can\'t verify it is the right computer.';
  }

  @override
  String get appClose => 'Close';

  @override
  String get appConnected => 'Connected';

  @override
  String appConnectedVia(String route) {
    return 'Connected · $route';
  }

  @override
  String get appConnecting => 'Connecting';

  @override
  String appConnectionLostRetry(int seconds) {
    final intl.NumberFormat secondsNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String secondsString = secondsNumberFormat.format(seconds);

    return 'Connection lost, retrying in ${secondsString}s';
  }

  @override
  String get appConnectionRevoked => 'The Mac revoked this device. Pair again.';

  @override
  String appInboxOpenCount(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    return '$countString open';
  }

  @override
  String get appKeepAliveBody =>
      'To get notified when a session needs input or finishes, the app has to run in the background. Android shows a small \"Agent Console is watching\" notification. You can turn it off under Paired Macs.';

  @override
  String get appKeepAliveEnable => 'Turn on';

  @override
  String get appKeepAliveTitle => 'Keep the connection in the background?';

  @override
  String get appLoadFailed => 'Couldn\'t load data. Please try again.';

  @override
  String get appName => 'Agent Console';

  @override
  String get appNoRouteToMac =>
      'Can\'t reach the Mac. Turn on Internet access on the Mac or join the same Wi-Fi.';

  @override
  String get appNotNow => 'Not now';

  @override
  String get appOpenMacs => 'Paired Macs';

  @override
  String get appPullToRefresh => 'Pull to refresh';

  @override
  String get appRetry => 'Retry';

  @override
  String get appRetryNow => 'Retry now';

  @override
  String get appRouteHome => 'Home Wi-Fi';

  @override
  String get appRouteInternet => 'Internet';

  @override
  String get appSettingsTitle => 'Settings';

  @override
  String get appTabChat => 'Chat';

  @override
  String get appTabInbox => 'Inbox';

  @override
  String get appTabSessions => 'Sessions';

  @override
  String get appTabVisualize => 'Visualize';

  @override
  String get appTakeover => 'Take over';

  @override
  String appTakeoverFailed(String reason) {
    return 'Could not take over: $reason';
  }

  @override
  String appThroughNode(String node, String primary) {
    return 'Through $node · $primary isn\'t reachable';
  }

  @override
  String appThroughNodeOnly(String node) {
    return 'Through $node';
  }

  @override
  String get appViewOnly => 'View only';

  @override
  String get bridgeErrorBusy => 'The Mac is busy. Try again.';

  @override
  String get bridgeErrorDisconnected => 'Not connected to the Mac.';

  @override
  String get bridgeErrorInternal => 'Something went wrong on the Mac.';

  @override
  String get bridgeErrorInvalid => 'The Mac didn\'t accept that request.';

  @override
  String get bridgeErrorNotFound => 'The Mac couldn\'t find that.';

  @override
  String get bridgeErrorNotReachable => 'The Mac couldn\'t reach it.';

  @override
  String get bridgeErrorTimeout => 'The Mac didn\'t answer in time.';

  @override
  String get bridgeErrorUnauthorized =>
      'The Mac doesn\'t accept this phone. Pair again.';

  @override
  String get bridgeErrorUnknown => 'The Mac refused the request.';

  @override
  String get bridgeErrorViewOnly => 'This session is view only.';

  @override
  String bridgeErrorWithDetail(String error, String detail) {
    return '$error $detail';
  }

  @override
  String get chatActivityIdle => 'Idle';

  @override
  String get chatAnswerChecking => 'Checking your earlier answer…';

  @override
  String chatAnswerDelivered(String answer) {
    return 'Your earlier answer ($answer) was already delivered. Nothing more was sent.';
  }

  @override
  String get chatAnswerFailed => 'Couldn\'t send the answer. Please try again.';

  @override
  String chatAnswerMayDeliver(String answer) {
    return 'Your earlier answer ($answer) may still be delivered. Tap again to send this one instead.';
  }

  @override
  String get chatAnswerOnMac => 'Answer on the Mac';

  @override
  String get chatAttachPhoto => 'Attach a photo';

  @override
  String get chatCompactConfirm =>
      'Compact this session\'s context? Claude summarises the conversation so far to free room. This cannot be undone.';

  @override
  String get chatCompactTitle => 'Compact context';

  @override
  String get chatCompactTooltip => 'Compact';

  @override
  String get chatCompactionTitle => 'Conversation compacted';

  @override
  String get chatComposerHint => 'Message this session';

  @override
  String get chatContext => 'Context';

  @override
  String get chatControlConsole => 'Console';

  @override
  String get chatControlJob => 'Background job';

  @override
  String get chatCopied => 'Copied';

  @override
  String get chatCopyCode => 'Copy';

  @override
  String get chatEffortChip => 'Effort';

  @override
  String get chatEffortHigh => 'High';

  @override
  String get chatEffortLow => 'Low';

  @override
  String get chatEffortMax => 'Max';

  @override
  String get chatEffortMedium => 'Medium';

  @override
  String get chatEffortSheetTitle => 'Choose an effort level';

  @override
  String get chatEffortXhigh => 'Extra High';

  @override
  String get chatEmpty => 'No messages yet.';

  @override
  String chatFolderGoneNotice(String path) {
    return 'This session\'s folder is gone: $path';
  }

  @override
  String get chatFolderGoneReason =>
      'Can\'t reply or resume: this session\'s folder is gone';

  @override
  String get chatLimitFiveHours => '5h';

  @override
  String get chatLimitWeek => 'Week';

  @override
  String get chatLoadOlder => 'Load older messages';

  @override
  String get chatMarkArrow => 'Arrow';

  @override
  String get chatMarkBox => 'Box';

  @override
  String get chatMarkCircle => 'Circle';

  @override
  String get chatMarkClear => 'Clear';

  @override
  String get chatMarkFailed => 'Could not prepare the picture';

  @override
  String get chatMarkNext => 'Next';

  @override
  String get chatMarkPen => 'Pen';

  @override
  String get chatMarkRed => 'Red';

  @override
  String get chatMarkRendering => 'Preparing the picture';

  @override
  String get chatMarkUndo => 'Undo';

  @override
  String get chatMarkWhite => 'White';

  @override
  String get chatMarkYellow => 'Yellow';

  @override
  String get chatMediaAi => 'AI-generated';

  @override
  String get chatMediaDownload => 'Download';

  @override
  String get chatMediaFailed => 'The download stopped. Tap to go on.';

  @override
  String get chatMediaHashFailed => 'The download did not match. Try again.';

  @override
  String get chatMediaKindAudio => 'Sound';

  @override
  String get chatMediaKindFile => 'File';

  @override
  String get chatMediaKindImage => 'Picture';

  @override
  String get chatMediaKindVideo => 'Video';

  @override
  String chatMediaMobileAsk(String size) {
    return 'This file is $size. Download it on mobile data?';
  }

  @override
  String get chatMediaNotNow => 'Not Now';

  @override
  String chatMediaOpen(String name) {
    return 'Open $name';
  }

  @override
  String chatMediaProgress(String percent) {
    return 'Downloading, $percent%';
  }

  @override
  String chatMediaSaved(String name) {
    return 'Saved $name to the app\'s files';
  }

  @override
  String get chatModelChip => 'Model';

  @override
  String get chatModelOlder => 'More models';

  @override
  String get chatModelSheetTitle => 'Choose a model';

  @override
  String get chatMultiSelectOnMac =>
      'This question allows several answers. Answer it on the Mac.';

  @override
  String get chatMuteSession => 'Mute notifications for this session';

  @override
  String get chatNewMessages => 'New messages';

  @override
  String get chatNewMessagesBelow => 'New messages';

  @override
  String chatPendingPermission(String tool) {
    return 'Permission needed: $tool';
  }

  @override
  String get chatPendingQuestion => 'Question from Claude';

  @override
  String get chatPhotoCamera => 'Take a photo';

  @override
  String get chatPhotoCaptionHint => 'Add a caption (optional)';

  @override
  String get chatPhotoGallery => 'Choose from library';

  @override
  String get chatPhotoPickFailed => 'Could not open the camera or library.';

  @override
  String get chatPhotoSent => 'Photo sent';

  @override
  String get chatPhotoTitle => 'Send a photo';

  @override
  String get chatPickPending => 'Applying';

  @override
  String get chatPictureClose => 'Close picture';

  @override
  String get chatPictureFailed => 'Could not load the picture';

  @override
  String get chatPictureMarkup => 'Mark up';

  @override
  String get chatPictureOpen => 'Open picture';

  @override
  String get chatPictureReply => 'Reply';

  @override
  String get chatQueued => 'waiting';

  @override
  String get chatSelectSession => 'Select a session to see its chat.';

  @override
  String get chatSend => 'Send';

  @override
  String get chatSendBusy => 'Sending';

  @override
  String get chatSendError => 'Couldn\'t send the message. Please try again.';

  @override
  String get chatSendFailed => 'Not sent';

  @override
  String get chatSendNow => 'Send now';

  @override
  String get chatSendNowBody =>
      'Claude stops the current turn and runs this waiting message right away.';

  @override
  String get chatSendNowFailed => 'Could not interrupt';

  @override
  String get chatSendNowTitle => 'Interrupt the running turn to send now?';

  @override
  String get chatSending => 'sending';

  @override
  String get chatSent => 'sent';

  @override
  String get chatShellHeader => 'Shell command';

  @override
  String get chatShellHint =>
      'Send runs it like ! in the terminal · delete the ! to send a message instead';

  @override
  String chatShellRunsIn(String folder) {
    return 'runs in $folder · Claude sees the output';
  }

  @override
  String get chatShellWillRun => 'Will run';

  @override
  String get chatShowOutput => 'Show output';

  @override
  String get chatSlashBadgeMac => 'Mac app';

  @override
  String get chatSlashBadgeTerminal => 'Terminal';

  @override
  String get chatSlashBadgeUnavailable => 'Unavailable';

  @override
  String get chatSlashClear => 'Clear the conversation and start fresh';

  @override
  String get chatSlashCompact =>
      'Summarise the conversation to free up context';

  @override
  String get chatSlashContext => 'Show how much context is used';

  @override
  String get chatSlashCost => 'Show the cost of this session';

  @override
  String get chatSlashEffort => 'Change the effort level';

  @override
  String get chatSlashHeader => 'Commands';

  @override
  String chatSlashHeldCompact(String command) {
    return '$command can\'t compact this session from the phone yet. Run it on your Mac.';
  }

  @override
  String chatSlashHeldMac(String command) {
    return '$command runs in the app on your Mac, so it wasn\'t sent.';
  }

  @override
  String chatSlashHeldOption(String command) {
    return '$command changes a setting on your Mac. Change it there instead.';
  }

  @override
  String chatSlashHeldTerminal(String command) {
    return '$command opens in the terminal on your Mac, so it wasn\'t sent.';
  }

  @override
  String chatSlashHeldUnavailable(String command) {
    return '$command isn\'t available in this session.';
  }

  @override
  String chatSlashHeldUnknown(String command) {
    return '$command isn\'t a command of this session, so it wasn\'t sent.';
  }

  @override
  String get chatSlashHelp => 'Show help';

  @override
  String get chatSlashInit => 'Write a CLAUDE.md for this project';

  @override
  String get chatSlashListNotHere =>
      'Commands of this session can\'t be listed from this Mac.';

  @override
  String get chatSlashListNotLoaded =>
      'Commands appear once this session is open.';

  @override
  String get chatSlashMemory => 'Edit memory files';

  @override
  String get chatSlashModel => 'Change the model';

  @override
  String get chatSlashRename => 'Rename this session';

  @override
  String get chatSlashReview => 'Review a pull request';

  @override
  String get chatSlashRewind => 'Go back to an earlier point';

  @override
  String get chatSlashSecurityReview => 'Security review of pending changes';

  @override
  String get chatSlashStatus => 'Show version, model and account';

  @override
  String get chatSlashTodos => 'Show the current task list';

  @override
  String get chatSlashUsage => 'Show plan usage limits';

  @override
  String get chatSuggestionUse => 'Use';

  @override
  String get chatTakeoverBody =>
      'The Mac will reopen this session in Console\'s Terminal (claude --resume). The original must be closed. If Claude asks anything, answer on the Mac.';

  @override
  String get chatTakeoverBusyBody =>
      'The session is running; the current turn will be cut off.';

  @override
  String get chatTakeoverBusyTitle => 'Session is running';

  @override
  String get chatTakeoverHint =>
      'Opened outside Console, view only. Take it over to message it from your phone.';

  @override
  String get chatTakeoverRunning => 'Taking over…';

  @override
  String get chatTakeoverStopBody =>
      'Stop the session on the Mac (Claude desktop / VS Code) and reopen it in Console so you can message it from the phone?';

  @override
  String get chatTakeoverTitle => 'Take over this session?';

  @override
  String get chatToolStepOne => '1 tool step';

  @override
  String chatToolStepsCount(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$countString tool steps',
      one: '$countString tool step',
    );
    return '$_temp0';
  }

  @override
  String get chatToolsCollapse => 'Collapse';

  @override
  String get chatToolsExpand => 'Expand';

  @override
  String chatTurnFailedNotice(String why) {
    return 'This turn failed. $why';
  }

  @override
  String get chatUnmuteSession => 'Unmute this session';

  @override
  String get chatUpdating => 'Updating';

  @override
  String get chatViewOnlyChip => 'View only';

  @override
  String get chatViewOnlyReason => 'Opened outside Console, view only';

  @override
  String get consentAllow => 'Allow';

  @override
  String get consentAllowForEightHours => 'Allow for 8 Hours';

  @override
  String get consentAllowForSevenDays => 'Allow for 7 Days';

  @override
  String consentAskedAgain(String note) {
    return 'Asked again after your note: $note';
  }

  @override
  String get consentBannerAllow => 'Allow';

  @override
  String get consentBannerCancel => 'Cancel';

  @override
  String get consentBannerChange => 'Change…';

  @override
  String get consentBannerDeny => 'Deny';

  @override
  String get consentBannerDismiss => 'Dismiss';

  @override
  String get consentBannerLater => 'Later';

  @override
  String get consentBannerOpen => 'Open';

  @override
  String get consentBannerOpenForm => 'Open Form';

  @override
  String get consentBannerReply => 'Reply…';

  @override
  String get consentChange => 'Change…';

  @override
  String get consentChangeCancel => 'Cancel';

  @override
  String get consentChangePlaceholder => 'Say what to change';

  @override
  String get consentChangeSend => 'Send';

  @override
  String get consentDecidedAllowed => 'Allowed';

  @override
  String get consentDecidedAllowedAlways => 'Always Allowed';

  @override
  String get consentDecidedAllowedOnce => 'Allowed Once';

  @override
  String get consentDecidedDenied => 'Denied';

  @override
  String get consentDeny => 'Deny';

  @override
  String get consentNotchAllow => 'Allow';

  @override
  String get consentNotchAllowDetail => 'This time only';

  @override
  String get consentNotchAllowOnce => 'Allow Once';

  @override
  String get consentNotchAllowed => 'Allowed';

  @override
  String get consentNotchAlways => 'Always allow this';

  @override
  String get consentNotchAlwaysDetail => 'Don\'t ask again for this';

  @override
  String get consentNotchChange => 'Change…';

  @override
  String get consentNotchChanged => 'Changed';

  @override
  String get consentNotchDenied => 'Denied';

  @override
  String get consentNotchDeny => 'Deny';

  @override
  String get consentNotchDenyDetail => 'Claude tries something else';

  @override
  String get consentNotchLater => 'Later';

  @override
  String get consentNotchOpen => 'Open';

  @override
  String get consentNotchOpenForm => 'Open Form';

  @override
  String get consentNotchPermissionNeeded => 'Permission needed';

  @override
  String consentNotchWantsToUse(String tool) {
    return 'Claude wants to use $tool';
  }

  @override
  String get consentPair => 'Pair';

  @override
  String consentSecretRequest(String name) {
    return 'Save the secret $name in the Vault';
  }

  @override
  String consentSettingChange(String title) {
    return 'Change $title';
  }

  @override
  String get consentStopAndTakeOver => 'Stop and take over';

  @override
  String get consentStopAnyway => 'Stop anyway';

  @override
  String get consentTrayChange => 'Change…';

  @override
  String inboxAnsweredHere(String action) {
    return 'You answered: $action';
  }

  @override
  String inboxAnsweredOnMac(String action) {
    return 'Answered on the Mac: $action';
  }

  @override
  String get inboxBlocking => 'Waiting on You';

  @override
  String get inboxConfirmContinueBodyUnnamed =>
      'The newer copy on the other machine is kept beside it.';

  @override
  String inboxConfirmContinueTitle(String title) {
    return 'Continue $title here?';
  }

  @override
  String get inboxConfirmMoveAnywayTitle => 'Move anyway?';

  @override
  String get inboxConfirmMoveHereBody =>
      'Sessions continue here from the newest copy this machine holds. Work the old machine did after that is kept on it.';

  @override
  String get inboxConfirmMoveHereTitle => 'Move to this machine now?';

  @override
  String get inboxConfirmTakeBackBody =>
      'This machine becomes the primary again. Sessions that moved away come back when their turn ends.';

  @override
  String get inboxConfirmTakeBackTitle => 'Take Back?';

  @override
  String get inboxDeclined =>
      'The Mac didn\'t take that answer. Try again on the Mac.';

  @override
  String get inboxDone => 'Done';

  @override
  String get inboxEmptyBody => 'Requests from your Mac show up here.';

  @override
  String get inboxEmptyTitle => 'Nothing Needs You';

  @override
  String inboxGrantBot(String bot) {
    return 'For the bot $bot';
  }

  @override
  String get inboxGrantChecks =>
      'Its checks run on a machine marked for checks, else on the Mac';

  @override
  String inboxGrantCommands(String commands) {
    return 'It may run $commands';
  }

  @override
  String inboxGrantEnds(String date) {
    return 'This lasts until $date';
  }

  @override
  String get inboxGrantHeading => 'What it asks for';

  @override
  String inboxGrantMore(String list, String count) {
    return '$list and $count more';
  }

  @override
  String get inboxGrantNetwork => 'It may use the network';

  @override
  String get inboxGrantNoChecks => 'No checks run for it';

  @override
  String get inboxGrantNoCommands => 'It runs no commands';

  @override
  String get inboxGrantNoNetwork => 'It has no network';

  @override
  String get inboxGrantNoPaths => 'It changes no files';

  @override
  String get inboxGrantNoPublish => 'Notchling publishes nothing for it';

  @override
  String get inboxGrantNoTools => 'It uses no tools';

  @override
  String inboxGrantPaths(String paths) {
    return 'It may change files in $paths';
  }

  @override
  String inboxGrantProject(String project) {
    return 'In the project $project';
  }

  @override
  String inboxGrantPublish(String actions) {
    return 'Notchling may $actions for it on GitHub';
  }

  @override
  String get inboxGrantPublishChild => 'file sub-issues';

  @override
  String get inboxGrantPublishComment => 'write a status comment';

  @override
  String get inboxGrantPublishDraftPr => 'open a draft pull request';

  @override
  String get inboxGrantPublishIssue => 'file issues';

  @override
  String get inboxGrantPublishLabel => 'set labels';

  @override
  String get inboxGrantPublishPush => 'push its branch';

  @override
  String get inboxGrantPublishReady => 'mark the pull request ready';

  @override
  String get inboxGrantPublishUnlabel => 'remove labels';

  @override
  String inboxGrantStepUp(String model, String tool, String effort) {
    return 'When that fails, it steps up to $model in $tool at $effort';
  }

  @override
  String inboxGrantTools(String tools) {
    return 'It may use $tools';
  }

  @override
  String inboxGrantWriter(String model, String tool, String effort) {
    return 'It writes with $model in $tool at $effort';
  }

  @override
  String get inboxInfo => 'Info';

  @override
  String get inboxNeedsYou => 'Needs You';

  @override
  String get inboxOpenOnMac => 'Open on Mac';

  @override
  String get inboxOutcomeApplied => 'Applied';

  @override
  String get inboxOutcomeApplying => 'Applying…';

  @override
  String get inboxOutcomeFailed => 'Failed';

  @override
  String inboxOutcomeFailedReason(String reason) {
    return 'Failed: $reason';
  }

  @override
  String get inboxOutcomeWithdrawn => 'Withdrawn';

  @override
  String inboxOutcomeWithdrawnReason(String reason) {
    return 'Withdrawn: $reason';
  }

  @override
  String inboxSentBack(String note) {
    return 'Sent back: $note';
  }

  @override
  String inboxStoppedMinutes(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Stopped $countString minutes ago',
      one: 'Stopped $countString minute ago',
    );
    return '$_temp0';
  }

  @override
  String get inboxStoppedNow => 'Stopped just now';

  @override
  String get inboxUnsupported => 'Notchling on this Mac has no inbox yet.';

  @override
  String get inboxVerdictCloses => 'Closes it as not planned';

  @override
  String get inboxVerdictComment => 'The comment';

  @override
  String get inboxVerdictConfidenceHigh => 'Code checked the evidence';

  @override
  String get inboxVerdictConfidenceLow => 'No code checked the evidence';

  @override
  String get inboxVerdictEdit => 'Edit Text';

  @override
  String get inboxVerdictEditCancel => 'Cancel';

  @override
  String get inboxVerdictEditSave => 'Save';

  @override
  String get inboxVerdictEditTitle => 'Edit the comment';

  @override
  String get inboxVerdictEditUnsupported =>
      'This Mac can\'t take edits from the phone. Edit the text on the Mac.';

  @override
  String get inboxVerdictHeading => 'What Send posts on GitHub';

  @override
  String inboxVerdictIssue(String repo, String number) {
    return 'Issue $repo #$number';
  }

  @override
  String inboxVerdictLabel(String label) {
    return 'Adds the label $label';
  }

  @override
  String inboxVerdictOutcome(String outcome) {
    return 'Verdict: $outcome';
  }

  @override
  String get inboxVerdictOutcomeDuplicate => 'duplicate';

  @override
  String get inboxVerdictOutcomeFits => 'fits the goals';

  @override
  String get inboxVerdictOutcomeNeedsDetails => 'needs details';

  @override
  String get inboxVerdictOutcomeNoFit => 'doesn\'t fit the goals';

  @override
  String get inboxVerdictOutcomeNotReproduced => 'not reproduced';

  @override
  String get inboxVerdictOutcomeReproduced => 'reproduced';

  @override
  String inboxVerdictStatus(String status) {
    return 'Moves it to $status';
  }

  @override
  String get inboxVerdictStatusSame => 'Its status stays';

  @override
  String get inboxVerdictTrustCollaborator => 'Written by a collaborator';

  @override
  String get inboxVerdictTrustStranger =>
      'Written by someone outside the project';

  @override
  String get itemExpired => 'Expired';

  @override
  String get itemWithdrawn => 'Withdrawn';

  @override
  String get languageName => 'English';

  @override
  String get machinesChoose => 'Choose a Machine';

  @override
  String machinesConfirmBody(String time, String old) {
    return 'Sessions continue there from $time. Work $old did after that is kept on $old.';
  }

  @override
  String machinesConfirmBodyJobs(String machine) {
    return '$machine holds no copy of your sessions, so it will only control jobs. Work done on the old machine stays there.';
  }

  @override
  String machinesConfirmBodyUnnamed(String time) {
    return 'Sessions continue there from $time. Work the old machine did after that is kept on it.';
  }

  @override
  String machinesConfirmTitle(String machine) {
    return 'Move to $machine now?';
  }

  @override
  String get machinesEmpty => 'No other machine is online.';

  @override
  String get machinesFailed => 'Couldn\'t start the move. Try again.';

  @override
  String get machinesIntro =>
      'Your main machine can\'t be reached. Pick the machine that should take over.';

  @override
  String get machinesJobsOnly => 'Controls jobs only';

  @override
  String get machinesMove => 'Move';

  @override
  String get machinesMoveAnyway => 'Move Anyway';

  @override
  String machinesMoving(String machine) {
    return 'Moving to $machine. Sessions continue there soon.';
  }

  @override
  String get machinesNotMaster => 'Can Be Master is off';

  @override
  String get machinesNotReady => 'Not ready to take over';

  @override
  String get machinesRelayedFallback =>
      'The old machine is reachable through another machine; nothing moved.';

  @override
  String machinesResume(String time) {
    return 'Can resume old sessions · copy from $time';
  }

  @override
  String get machinesRiskTitle => 'Move anyway?';

  @override
  String machinesRowLabel(String name, String detail) {
    return '$name, $detail';
  }

  @override
  String get machinesTitle => 'Choose a Machine';

  @override
  String get macsActive => 'In use';

  @override
  String get macsAdd => 'Add a Mac';

  @override
  String macsComputerHeadingLabel(int count, String name, String link) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$name, $link, $countString sessions',
      one: '$name, $link, $countString session',
    );
    return '$_temp0';
  }

  @override
  String get macsComputerOffline => 'Not connected';

  @override
  String get macsComputerRevoked => 'Revoked';

  @override
  String get macsKeepAliveHint =>
      'Get notifications while the app is in the background. Shows a small permanent notification.';

  @override
  String get macsKeepAliveSetting => 'Keep connection in the background';

  @override
  String get macsRemove => 'Remove Mac';

  @override
  String macsRemoveConfirm(String name) {
    return 'Remove “$name” from this phone?';
  }

  @override
  String get macsTitle => 'Paired Macs';

  @override
  String get macsUse => 'Use this Mac';

  @override
  String get notificationsChannelFinished => 'Finished sessions';

  @override
  String get notificationsChannelMessages => 'New messages from Claude';

  @override
  String get notificationsChannelNeedsYou => 'Sessions that need you';

  @override
  String get notificationsChannelWaiting => 'Waiting on you';

  @override
  String get notificationsFinishedBody => 'Done';

  @override
  String get notificationsNeedsBody => 'Needs your answer';

  @override
  String notificationsNeedsInputBody(String name) {
    return '$name is waiting.';
  }

  @override
  String get notificationsNeedsInputTitle => 'Session needs input';

  @override
  String get notificationsSummaryBody => 'Something new';

  @override
  String get notificationsWaitingLastCall => 'Last call: about a minute left';

  @override
  String get notificationsWaitingStill => 'Still waiting for you';

  @override
  String get notificationsWatching => 'Watching';

  @override
  String notificationsWatchingSessions(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Watching · $countString sessions',
      one: 'Watching · $countString session',
    );
    return '$_temp0';
  }

  @override
  String get pairingCameraDenied => 'Camera access is off. Use manual entry.';

  @override
  String get pairingCode => 'Pairing code (8 characters)';

  @override
  String get pairingDenied =>
      'The Mac refused this device, or the code expired.';

  @override
  String get pairingDeviceName => 'Device name';

  @override
  String get pairingFailed => 'Couldn\'t pair. Please try again.';

  @override
  String get pairingFingerprint => 'Certificate fingerprint (SHA-256)';

  @override
  String get pairingFingerprintMismatch =>
      'The Mac\'s certificate doesn\'t match the pinned fingerprint. Connection refused.';

  @override
  String get pairingHost => 'Mac address (IP or .local name)';

  @override
  String get pairingIntro =>
      'On the Mac, open Agent Console, choose Phone, then Pair a phone.';

  @override
  String get pairingInvalid => 'The pairing code isn\'t valid.';

  @override
  String get pairingInvalidFingerprint =>
      'The certificate fingerprint must contain 64 hexadecimal characters.';

  @override
  String get pairingInvalidHost => 'The Mac address isn\'t valid.';

  @override
  String get pairingInvalidPort => 'The port must be between 1 and 65535.';

  @override
  String get pairingInvalidQr => 'The pairing QR content isn\'t valid.';

  @override
  String get pairingManual => 'Enter manually';

  @override
  String get pairingPasteJson => 'Paste the QR content (JSON)';

  @override
  String get pairingPort => 'Port';

  @override
  String get pairingScan => 'Scan QR';

  @override
  String get pairingTitle => 'Pair with a Mac';

  @override
  String get pairingUnreachable =>
      'Couldn\'t reach the Mac. Check the network and address.';

  @override
  String get pairingWaiting => 'Waiting for the Mac to allow…';

  @override
  String get phoneBotsActionAllowOnce => 'Allow Once';

  @override
  String get phoneBotsActionApprove => 'Approve';

  @override
  String get phoneBotsActionCc => 'Cc';

  @override
  String get phoneBotsActionDeny => 'Deny';

  @override
  String get phoneBotsActionDraft => 'Draft';

  @override
  String get phoneBotsActionEdit => 'Change Text';

  @override
  String get phoneBotsActionFailed => 'The answer did not reach the Mac.';

  @override
  String get phoneBotsActionGrantsOnMac =>
      'Standing grants are set on the Mac.';

  @override
  String phoneBotsActionJudged(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Judge: $countString issues',
      one: 'Judge: $countString issue',
    );
    return '$_temp0';
  }

  @override
  String get phoneBotsActionPark => 'Park';

  @override
  String get phoneBotsActionPlan => 'Plan';

  @override
  String get phoneBotsActionReject => 'Reject';

  @override
  String get phoneBotsActionRetry => 'Retry';

  @override
  String get phoneBotsActionSave => 'Save Text';

  @override
  String get phoneBotsActionStop => 'Stop';

  @override
  String get phoneBotsActionSubject => 'Subject';

  @override
  String get phoneBotsActionTo => 'To';

  @override
  String get phoneBotsActionWaiting => 'Waits for you';

  @override
  String get phoneBotsActions => 'Actions';

  @override
  String get phoneBotsActionsEmpty => 'Nothing waits for you.';

  @override
  String get phoneBotsCheckDocs => 'Docs checks';

  @override
  String get phoneBotsCheckFlutter => 'Phone checks';

  @override
  String get phoneBotsCheckFull => 'Full checks';

  @override
  String get phoneBotsCheckReproBranch => 'Test on the branch';

  @override
  String get phoneBotsCheckReproMain => 'Test on main';

  @override
  String get phoneBotsCheckSelfTest => 'Self test';

  @override
  String phoneBotsCheckTime(String time) {
    return 'Checks took $time';
  }

  @override
  String phoneBotsChecksFailed(String count) {
    return '$count failed';
  }

  @override
  String phoneBotsChecksPassed(String count) {
    return '$count passed';
  }

  @override
  String phoneBotsChecksRunning(String count) {
    return '$count running';
  }

  @override
  String phoneBotsDurationMinutes(String minutes, String seconds) {
    return '${minutes}m ${seconds}s';
  }

  @override
  String phoneBotsDurationSeconds(String seconds) {
    return '${seconds}s';
  }

  @override
  String get phoneBotsEmptyBody =>
      'Work the bots propose or take on shows up here.';

  @override
  String get phoneBotsEmptyTitle => 'No work yet';

  @override
  String phoneBotsEpisodeTurns(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$countString turns',
      one: '$countString turn',
    );
    return '$_temp0';
  }

  @override
  String get phoneBotsEpisodes => 'Episodes';

  @override
  String get phoneBotsGroupBlocked => 'Blocked';

  @override
  String get phoneBotsGroupBuilding => 'Building';

  @override
  String get phoneBotsGroupClosed => 'Closed';

  @override
  String phoneBotsGroupCount(String name, String count) {
    return '$name ($count)';
  }

  @override
  String get phoneBotsGroupDone => 'Done';

  @override
  String get phoneBotsGroupParked => 'Parked';

  @override
  String get phoneBotsGroupPlanning => 'Planning';

  @override
  String get phoneBotsGroupProposed => 'Proposed';

  @override
  String get phoneBotsGroupQueued => 'Queued';

  @override
  String get phoneBotsGroupReview => 'Review';

  @override
  String get phoneBotsGroupWaitingForYou => 'Waiting for You';

  @override
  String phoneBotsHead(String sha) {
    return 'Commit $sha';
  }

  @override
  String get phoneBotsHeld => 'Held';

  @override
  String phoneBotsIssue(String number) {
    return 'Issue #$number';
  }

  @override
  String phoneBotsJoin(String first, String second) {
    return '$first · $second';
  }

  @override
  String get phoneBotsJournal => 'Journal';

  @override
  String get phoneBotsJournalEmpty => 'Nothing happened this day.';

  @override
  String get phoneBotsLoadFailed => 'Couldn\'t load the board.';

  @override
  String phoneBotsLogBy(String by) {
    return 'by $by';
  }

  @override
  String phoneBotsLogOther(String kind) {
    return '$kind';
  }

  @override
  String phoneBotsLogState(String from, String to) {
    return 'Moved from $from to $to';
  }

  @override
  String get phoneBotsMemory => 'Memory';

  @override
  String get phoneBotsMemoryEmpty => 'Nothing remembered yet.';

  @override
  String get phoneBotsNoteHint => 'Write a note for the bots';

  @override
  String get phoneBotsNoteSend => 'Send Note';

  @override
  String get phoneBotsNoteSent => 'The Mac has your note.';

  @override
  String get phoneBotsOpenRoom => 'Open Item';

  @override
  String get phoneBotsOutputFailed => 'Couldn\'t load this output.';

  @override
  String phoneBotsOutputLabel(String kind, String bot) {
    return '$kind from $bot';
  }

  @override
  String get phoneBotsOutputTitle => 'Output';

  @override
  String get phoneBotsOutputTruncated =>
      'The text is cut. The rest is on your Mac.';

  @override
  String phoneBotsOwner(String name) {
    return 'With $name';
  }

  @override
  String phoneBotsParkedUntil(String time) {
    return 'Comes back $time';
  }

  @override
  String get phoneBotsPersonalFailed =>
      'This Mac can\'t show its personal bots.';

  @override
  String get phoneBotsPersonalOpen => 'Personal Bots';

  @override
  String get phoneBotsPersonalTitle => 'Personal Bots';

  @override
  String get phoneBotsPlanOpenOnMac => 'Open on your Mac';

  @override
  String get phoneBotsPrCopied => 'Link copied.';

  @override
  String get phoneBotsPrCopy => 'Copy Link';

  @override
  String phoneBotsPrDraft(String number) {
    return 'Pull request #$number, draft';
  }

  @override
  String phoneBotsPrReady(String number) {
    return 'Pull request #$number, ready for review';
  }

  @override
  String phoneBotsProofCheck(
    String kind,
    String node,
    String result,
    String time,
  ) {
    return '$kind on $node: $result, $time';
  }

  @override
  String phoneBotsProofCommits(String commits) {
    return 'Commits: $commits';
  }

  @override
  String phoneBotsProofCost(String units, String tokens) {
    return '$units units, $tokens tokens';
  }

  @override
  String get phoneBotsProofFailed => 'Couldn\'t load the proof.';

  @override
  String phoneBotsProofFindings(String must, String should) {
    return '$must must fix, $should should fix';
  }

  @override
  String get phoneBotsProofLoading => 'Loading the proof';

  @override
  String phoneBotsProofProtected(String files) {
    return 'Protected: $files';
  }

  @override
  String phoneBotsProofRepro(String main, String branch) {
    return 'The test on main: $main. On the branch: $branch.';
  }

  @override
  String phoneBotsProofReview(int rounds, String model, String verdict) {
    final intl.NumberFormat roundsNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String roundsString = roundsNumberFormat.format(rounds);

    String _temp0 = intl.Intl.pluralLogic(
      rounds,
      locale: localeName,
      other: 'Review by $model: $verdict after $roundsString rounds',
      one: 'Review by $model: $verdict after 1 round',
    );
    return '$_temp0';
  }

  @override
  String get phoneBotsProofRoleCiFix => 'CI fix';

  @override
  String get phoneBotsProofRoleFix => 'fix';

  @override
  String get phoneBotsProofRoleReviewFix => 'review fix';

  @override
  String get phoneBotsProofRoleTest => 'test';

  @override
  String phoneBotsProofScope(String files, String lines) {
    return '$files files, $lines lines';
  }

  @override
  String phoneBotsProofSpec(String sha) {
    return 'Spec $sha';
  }

  @override
  String phoneBotsProofWriter(String model, String tool, String effort) {
    return 'Written by $model in $tool at $effort';
  }

  @override
  String phoneBotsProofZone(String result) {
    return 'Zone: $result';
  }

  @override
  String get phoneBotsResultFail => 'failed';

  @override
  String get phoneBotsResultOther => 'unknown';

  @override
  String get phoneBotsResultPass => 'passed';

  @override
  String get phoneBotsResultSkip => 'skipped';

  @override
  String get phoneBotsResultTimeout => 'timed out';

  @override
  String get phoneBotsRoomLoadFailed => 'Couldn\'t load this item.';

  @override
  String get phoneBotsRoomLog => 'Log';

  @override
  String get phoneBotsRoomMore => 'More lines are on your Mac.';

  @override
  String get phoneBotsRoomNone => 'Nothing yet';

  @override
  String get phoneBotsRoomNotes => 'Notes';

  @override
  String get phoneBotsRoomOutputs => 'Outputs';

  @override
  String get phoneBotsRoomProgress => 'Progress';

  @override
  String get phoneBotsRoomProof => 'Proof';

  @override
  String get phoneBotsRoomTasks => 'Tasks';

  @override
  String phoneBotsRounds(String fix, String review, String ci) {
    return 'Fix rounds $fix · Review rounds $review · CI rounds $ci';
  }

  @override
  String get phoneBotsRowIdle => 'Nothing waits for you';

  @override
  String phoneBotsRowWaiting(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$countString items wait for you',
      one: '$countString item waits for you',
    );
    return '$_temp0';
  }

  @override
  String get phoneBotsSecretForever => 'Until you revoke it';

  @override
  String get phoneBotsSecretOwnerOnly => 'Your turns only';

  @override
  String get phoneBotsSecretRevoke => 'Revoke';

  @override
  String phoneBotsSecretRevokeConfirm(String entry) {
    return 'Stop the bot using $entry? Sharing it again needs the Mac.';
  }

  @override
  String phoneBotsSecretRevokeFailed(String entry) {
    return 'Couldn\'t revoke $entry. Try again.';
  }

  @override
  String phoneBotsSecretRevoked(String entry) {
    return 'Revoked $entry';
  }

  @override
  String get phoneBotsSecretTainted => 'Used after outside text';

  @override
  String phoneBotsSecretUntil(String date) {
    return 'Until $date';
  }

  @override
  String phoneBotsSecretUses(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Used $countString times this week',
      one: 'Used once this week',
    );
    return '$_temp0';
  }

  @override
  String get phoneBotsSecrets => 'Secrets';

  @override
  String get phoneBotsSecretsEmpty => 'This bot uses no secrets.';

  @override
  String get phoneBotsStepBudget => 'Budget used';

  @override
  String get phoneBotsStepChatEnded => 'Chat reply ended';

  @override
  String get phoneBotsStepChatFailed => 'Chat reply failed';

  @override
  String get phoneBotsStepChatHeld => 'Chat reply held by a usage limit';

  @override
  String get phoneBotsStepChatRefused => 'Chat message refused';

  @override
  String get phoneBotsStepChatStarted => 'Chat reply started';

  @override
  String get phoneBotsStepChatStopped => 'Chat reply stopped';

  @override
  String get phoneBotsStepChecking => 'Checking';

  @override
  String get phoneBotsStepCheckingRepro => 'Checking the test';

  @override
  String get phoneBotsStepCi => 'Waiting for CI';

  @override
  String get phoneBotsStepCiRed => 'CI failed';

  @override
  String get phoneBotsStepFixing => 'Fixing';

  @override
  String get phoneBotsStepLeftover =>
      'An earlier check left files behind on the Mac';

  @override
  String get phoneBotsStepLimit => 'Limit reached';

  @override
  String get phoneBotsStepLowDisk => 'The Mac\'s disk is nearly full';

  @override
  String get phoneBotsStepLowMemory => 'The Mac is short of memory';

  @override
  String get phoneBotsStepNeedsNetwork => 'Needs the network';

  @override
  String get phoneBotsStepNoMachine => 'No machine free';

  @override
  String get phoneBotsStepOther => 'Something else happened';

  @override
  String get phoneBotsStepPreparing => 'Preparing the Mac';

  @override
  String get phoneBotsStepProtected => 'Protected files';

  @override
  String get phoneBotsStepPublishing => 'Opening the pull request';

  @override
  String get phoneBotsStepReReviewing => 'Reviewing again';

  @override
  String get phoneBotsStepReady => 'Ready to merge';

  @override
  String get phoneBotsStepReminder => 'Reminder shown';

  @override
  String get phoneBotsStepReproUnclear => 'Test does not show the bug';

  @override
  String get phoneBotsStepReviewSplit => 'Reviewers disagree';

  @override
  String get phoneBotsStepReviewing => 'Reviewing';

  @override
  String get phoneBotsStepRoutineDropped =>
      'Routine skipped while the Mac slept';

  @override
  String get phoneBotsStepRoutineEnded => 'Routine ended';

  @override
  String get phoneBotsStepRoutineRetry => 'Routine will try again';

  @override
  String get phoneBotsStepRoutineStarted => 'Routine started';

  @override
  String get phoneBotsStepRoutineTimedOut =>
      'Routine took too long and was stopped';

  @override
  String get phoneBotsStepSlowHere => 'The checks take too long on the Mac';

  @override
  String get phoneBotsStepStepUp => 'Fixing with a stronger model';

  @override
  String get phoneBotsStepTooBig => 'Change too big';

  @override
  String get phoneBotsStepUnsaved => 'Couldn\'t save';

  @override
  String get phoneBotsStepVaultOff => 'Vault is off';

  @override
  String get phoneBotsStepWip => 'Waiting for a free slot';

  @override
  String get phoneBotsStepWriting => 'Writing';

  @override
  String get phoneBotsStopAll => 'Stop All';

  @override
  String get phoneBotsStopAllCancel => 'Cancel';

  @override
  String get phoneBotsStopAllConfirm =>
      'Stop every personal bot that is answering now?';

  @override
  String phoneBotsStopAllDone(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Stopped $countString answers',
      one: 'Stopped $countString answer',
    );
    return '$_temp0';
  }

  @override
  String get phoneBotsTaskDoing => 'Doing';

  @override
  String get phoneBotsTaskDone => 'Done';

  @override
  String get phoneBotsTaskSkipped => 'Skipped';

  @override
  String get phoneBotsTaskTodo => 'To do';

  @override
  String phoneBotsTasks(String done, String total) {
    return '$done of $total tasks';
  }

  @override
  String get phoneBotsTitle => 'Bots';

  @override
  String get phoneBotsVerdictChanges => 'changes needed';

  @override
  String get phoneBotsVerdictMerge => 'approved';

  @override
  String get phoneBotsVerdictOther => 'no verdict';

  @override
  String phoneBotsWeekShare(String percent) {
    return '$percent% of the week\'s budget';
  }

  @override
  String phoneBotsWriterRuns(int runs, String ups) {
    final intl.NumberFormat runsNumberFormat = intl.NumberFormat.decimalPattern(
      localeName,
    );
    final String runsString = runsNumberFormat.format(runs);

    String _temp0 = intl.Intl.pluralLogic(
      runs,
      locale: localeName,
      other: '$runsString writer runs · $ups with a stronger model',
      one: '1 writer run · $ups with a stronger model',
    );
    return '$_temp0';
  }

  @override
  String get sessionsAllProjects => 'All projects';

  @override
  String get sessionsArchive => 'Archive';

  @override
  String sessionsArchivedToast(String name) {
    return 'Archived $name';
  }

  @override
  String get sessionsComputerNoSessions => 'No sessions';

  @override
  String sessionsDaysShort(int n) {
    final intl.NumberFormat nNumberFormat = intl.NumberFormat.decimalPattern(
      localeName,
    );
    final String nString = nNumberFormat.format(n);

    return '$nString d';
  }

  @override
  String get sessionsEmptyBody =>
      'Claude Code sessions on your Mac show up here.';

  @override
  String get sessionsEmptyTitle => 'No sessions yet';

  @override
  String get sessionsFilteredEmpty => 'No sessions in this project.';

  @override
  String get sessionsFolderMissing => 'Folder missing';

  @override
  String sessionsGroupLabel(int count, String state) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$state, $countString sessions',
      one: '$state, $countString session',
    );
    return '$_temp0';
  }

  @override
  String get sessionsHeldCancel => 'Cancel';

  @override
  String get sessionsHeldDismiss => 'Dismiss';

  @override
  String get sessionsHeldFailed => 'Couldn\'t update that command. Try again.';

  @override
  String sessionsHeldOn(String name) {
    return 'Held on $name';
  }

  @override
  String get sessionsHeldSend => 'Send';

  @override
  String get sessionsHeldStillSend => 'Still send?';

  @override
  String get sessionsHeldWaiting => 'Waiting';

  @override
  String sessionsHoursShort(int n) {
    final intl.NumberFormat nNumberFormat = intl.NumberFormat.decimalPattern(
      localeName,
    );
    final String nString = nNumberFormat.format(n);

    return '$nString h';
  }

  @override
  String get sessionsJustNow => 'Just now';

  @override
  String sessionsMinutesShort(int n) {
    final intl.NumberFormat nNumberFormat = intl.NumberFormat.decimalPattern(
      localeName,
    );
    final String nString = nNumberFormat.format(n);

    return '$nString min';
  }

  @override
  String get sessionsModelDefault => 'Default';

  @override
  String get sessionsNewSession => 'New session';

  @override
  String sessionsNewSessionConfirmBody(String folder) {
    return 'Claude will run in $folder on the Mac.';
  }

  @override
  String get sessionsNewSessionConfirmTitle => 'Start a new session?';

  @override
  String get sessionsNewSessionFailed =>
      'Couldn\'t start a new session. Please try again.';

  @override
  String get sessionsNewSessionFolder => 'Folder';

  @override
  String get sessionsNewSessionModel => 'Model';

  @override
  String get sessionsNewSessionNoProjects => 'No recent folders on the Mac.';

  @override
  String get sessionsNewSessionOpen => 'Start';

  @override
  String get sessionsNewSessionStarted => 'The Mac started a new session.';

  @override
  String get sessionsNodeOffline => 'Offline';

  @override
  String sessionsNodeOn(String name) {
    return 'On $name';
  }

  @override
  String sessionsNodeOnOffline(String name) {
    return 'On $name, offline';
  }

  @override
  String sessionsRunningSubagents(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$countString subagents running',
      one: '$countString subagent running',
    );
    return '$_temp0';
  }

  @override
  String get sessionsSearchHint => 'Search sessions';

  @override
  String sessionsSearchNoMatch(String query) {
    return 'No sessions match “$query”.';
  }

  @override
  String get sessionsStateDone => 'Done';

  @override
  String get sessionsStateExited => 'Ended';

  @override
  String get sessionsStateNeedsInput => 'Needs Input';

  @override
  String get sessionsStateRunning => 'Working';

  @override
  String sessionsSubagentsHide(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Hide $countString subagents',
      one: 'Hide $countString subagent',
    );
    return '$_temp0';
  }

  @override
  String sessionsSubagentsShow(int count) {
    final intl.NumberFormat countNumberFormat =
        intl.NumberFormat.decimalPattern(localeName);
    final String countString = countNumberFormat.format(count);

    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Show $countString subagents',
      one: 'Show $countString subagent',
    );
    return '$_temp0';
  }

  @override
  String get sessionsTakeoverShort => 'Take over';

  @override
  String get sessionsUndo => 'Undo';

  @override
  String get settingsNotifications => 'Notifications';

  @override
  String get settingsSound => 'Notification sounds';

  @override
  String get settingsSoundHint =>
      'A soft sound for new messages and sessions that need you while the app is open.';

  @override
  String get settingsTheme => 'Appearance';

  @override
  String get settingsThemeDark => 'Dark';

  @override
  String get settingsThemeLight => 'Light';

  @override
  String get settingsThemeSystem => 'System';

  @override
  String get visualizeBundleMissing =>
      'The viz bundle is missing. Run tool/sync_viz.sh and rebuild.';

  @override
  String get visualizeLoadFailed =>
      'Couldn\'t load the visualization. Please try again.';

  @override
  String visualizePhoneError(String message) {
    return 'Couldn\'t show the device: $message';
  }

  @override
  String get visualizePhoneNoPermission =>
      'The Mac hasn\'t granted Screen Recording to Agent Console.';

  @override
  String get visualizePhoneNoWindow =>
      'No device window is showing on the Mac.';

  @override
  String get visualizePhoneStarting => 'Waiting for frames from the Mac…';

  @override
  String get visualizeSelectSession =>
      'Select a session to see its visualization.';

  @override
  String get visualizeSuggested => 'Suggested';

  @override
  String get visualizeTabChart => 'Chart';

  @override
  String get visualizeTabDiagram => 'Diagram';

  @override
  String get visualizeTabEntity => 'Entity';

  @override
  String get visualizeTabFlow => 'Flow';

  @override
  String get visualizeTabPhone => 'Phone';

  @override
  String get visualizeTabWeb => 'Web';

  @override
  String get visualizeWebCandidates => 'Running on the Mac';

  @override
  String get visualizeWebFailed =>
      'Couldn\'t capture the page. Please try again.';

  @override
  String get visualizeWebHint =>
      'Start the dev server on the Mac and refresh, or pick another address below.';

  @override
  String get visualizeWebNoUrl =>
      'This session has no web address yet. Enter one above.';

  @override
  String get visualizeWebRefresh => 'Capture again';

  @override
  String get visualizeWebUrl => 'Page address (localhost on the Mac)';

  @override
  String get voiceEngineError => 'Transcription failed. Try again.';

  @override
  String get voiceMicCancel => 'Cancel transcription';

  @override
  String get voiceMicStart => 'Dictate';

  @override
  String get voiceMicStop => 'Stop and transcribe';

  @override
  String get voiceModelMissing => 'The speech model is missing from this app.';

  @override
  String get voiceNoSpeech =>
      'No speech heard. Try speaking closer to the mic.';

  @override
  String get voiceOpenSettings => 'Open settings';

  @override
  String get voicePermissionDenied => 'Microphone access is off.';

  @override
  String get voiceRecorderError => 'Could not record.';

  @override
  String get voiceTooLong => 'Stopped at 60 seconds.';

  @override
  String get voiceTranscribing => 'Transcribing…';
}
