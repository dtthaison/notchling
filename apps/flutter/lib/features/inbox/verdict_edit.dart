import 'package:flutter/material.dart';

import '../../app/theme/tokens.dart';
import '../../app/widgets/common.dart';
import '../../core/net/bridge_client.dart';
import '../../l10n/app_localizations.dart';
import '../chat/send_now_markers.dart';
import '../connection/bridge_errors.dart';

typedef VerdictSave = Future<void> Function(String text);

extension VerdictApi on BridgeClient {
  Future<void> verdictEdit(String itemId, String text) async {
    await request('bots.verdictEdit', <String, Object?>{
      'itemId': itemId,
      'text': text,
    }, const Duration(seconds: 30));
  }
}

Future<bool> showVerdictEditSheet(
  BuildContext context, {
  required String text,
  required VerdictSave save,
}) async {
  final bool? saved = await showModalBottomSheet<bool>(
    context: context,
    isScrollControlled: true,
    useSafeArea: true,
    showDragHandle: true,
    builder: (BuildContext context) => VerdictEditSheet(text: text, save: save),
  );
  return saved ?? false;
}

class VerdictEditSheet extends StatefulWidget {
  const VerdictEditSheet({super.key, required this.text, required this.save});

  final String text;
  final VerdictSave save;

  @override
  State<VerdictEditSheet> createState() => _VerdictEditSheetState();
}

class _VerdictEditSheetState extends State<VerdictEditSheet> {
  late final TextEditingController _text = TextEditingController(text: widget.text);
  bool _saving = false;
  bool _unsupported = false;
  BridgeException? _error;

  @override
  void initState() {
    super.initState();
    _text.addListener(() => setState(() {}));
  }

  @override
  void dispose() {
    _text.dispose();
    super.dispose();
  }

  Future<void> _save() async {
    setState(() {
      _saving = true;
      _error = null;
    });
    try {
      await widget.save(_text.text);
      if (mounted) Navigator.of(context).pop(true);
    } on BridgeException catch (error) {
      if (!mounted) return;
      setState(() {
        _saving = false;
        _unsupported = isNoSuchOp(error);
        _error = _unsupported ? null : error;
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final AppL10n l10n = AppL10n.of(context);
    final Kit kit = Kit.of(context);
    final String now = _text.text.trim();
    final bool changed = now.isNotEmpty && now != widget.text.trim();
    return Padding(
      padding: EdgeInsets.fromLTRB(
        Space.lg,
        0,
        Space.lg,
        Space.lg + MediaQuery.viewInsetsOf(context).bottom,
      ),
      child: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text(l10n.inboxVerdictEditTitle, style: kit.heading),
            const SizedBox(height: Space.md),
            TextField(
              key: const ValueKey<String>('verdict-edit-text'),
              controller: _text,
              enabled: !_saving && !_unsupported,
              minLines: 4,
              maxLines: 12,
            ),
            if (_unsupported) ...<Widget>[
              const SizedBox(height: Space.sm),
              Text(l10n.inboxVerdictEditUnsupported, style: kit.bodySm),
            ],
            if (_error != null) ...<Widget>[
              const SizedBox(height: Space.sm),
              Text(bridgeErrorLine(l10n, _error!), style: kit.bodySm.copyWith(color: kit.danger)),
            ],
            const SizedBox(height: Space.md),
            Wrap(
              spacing: Space.sm,
              runSpacing: Space.sm,
              children: <Widget>[
                PrimaryButton(
                  label: l10n.inboxVerdictEditSave,
                  onPressed: changed && !_saving && !_unsupported ? _save : null,
                ),
                SecondaryButton(
                  label: l10n.inboxVerdictEditCancel,
                  onPressed: () => Navigator.of(context).pop(false),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}
