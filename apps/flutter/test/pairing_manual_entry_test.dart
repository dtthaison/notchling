import 'package:agent_console/app/widgets/common.dart';
import 'package:agent_console/core/pairing/pairing_payload.dart';
import 'package:agent_console/features/pairing/pairing_controller.dart';
import 'package:agent_console/features/pairing/pairing_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

import 'support/harness.dart';

const String _fingerprint =
    '20d3c003d553a68bd969f5663f4b747be987a2874fe13bb025fe07710b829445';
const String _hostLabel = 'Mac address (IP or .local name)';
const String _portLabel = 'Port';
const String _fingerprintLabel = 'Certificate fingerprint (SHA-256)';
const String _codeLabel = 'Pairing code (8 characters)';

class _RecordingPairingController extends PairingController {
  final List<PairingPayload> submissions = <PairingPayload>[];

  @override
  Future<bool> pair(PairingPayload payload) async {
    submissions.add(payload);
    return true;
  }
}

Future<_RecordingPairingController> _submit(
  WidgetTester tester, {
  Map<String, String> overrides = const <String, String>{},
}) async {
  tester.view.physicalSize = const Size(430, 900);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final _RecordingPairingController controller = _RecordingPairingController();
  await tester.pumpWidget(
    ProviderScope(
      overrides: [pairingControllerProvider.overrideWith(() => controller)],
      child: host(const PairingScreen(), screen: true),
    ),
  );
  final Map<String, String> values = <String, String>{
    _hostLabel: 'mac.local',
    _portLabel: '47821',
    _fingerprintLabel: _fingerprint,
    _codeLabel: 'XRSCD75H',
    ...overrides,
  };
  for (final MapEntry<String, String> field in values.entries) {
    await tester.enterText(
      find.byWidgetPredicate(
        (Widget widget) =>
            widget is TextField && widget.decoration?.labelText == field.key,
      ),
      field.value,
    );
  }
  await tester.tap(find.widgetWithText(PrimaryButton, 'Pair'));
  await tester.pump();
  return controller;
}

void main() {
  testWidgets(
    'manual pairing accepts an uppercase fingerprint with colons and spaces',
    (WidgetTester tester) async {
      final String separated = List<String>.generate(
        _fingerprint.length ~/ 2,
        (int byte) => _fingerprint.substring(byte * 2, byte * 2 + 2),
      ).join(': ').toUpperCase();
      final _RecordingPairingController controller = await _submit(
        tester,
        overrides: <String, String>{_fingerprintLabel: separated},
      );

      expect(
        controller.submissions.map(
          (PairingPayload payload) => payload.fingerprint,
        ),
        <String>[_fingerprint],
      );
    },
  );

  for (final (String field, String label, String input, String message)
      in <(String, String, String, String)>[
        ('host', _hostLabel, 'bad/host', "The Mac address isn't valid."),
        ('port', _portLabel, '65536', 'The port must be between 1 and 65535.'),
        (
          'fingerprint',
          _fingerprintLabel,
          'AB:CD',
          'The certificate fingerprint must contain 64 hexadecimal characters.',
        ),
        ('code', _codeLabel, 'SHORT', "The pairing code isn't valid."),
      ]) {
    testWidgets('manual pairing identifies an invalid $field', (
      WidgetTester tester,
    ) async {
      final _RecordingPairingController controller = await _submit(
        tester,
        overrides: <String, String>{label: input},
      );

      expect(find.text(message), findsOneWidget);
      expect(controller.submissions, isEmpty);
    });
  }
}
