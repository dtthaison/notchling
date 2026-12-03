import 'dart:convert';

import '../net/tunnel.dart';
import '../protocol/json.dart';

enum PairingField { host, port, fingerprint, code }

class PairingFormatException implements Exception {
  const PairingFormatException(this.message) : field = null;

  PairingFormatException.invalidField(PairingField invalidField)
      : message = invalidField.name,
        field = invalidField;

  final String message;
  final PairingField? field;

  @override
  String toString() => 'PairingFormatException: $message';
}

final RegExp _fingerprintPattern = RegExp(r'^[0-9a-f]{64}$');
final RegExp _codePattern = RegExp(r'^[A-Z0-9]{8}$');
final RegExp _hostPattern = RegExp(r'^[A-Za-z0-9.:\-_]+$');

class PairingPayload {
  const PairingPayload({required this.name, required this.port, required this.fingerprint, required this.hosts, required this.code, this.tunnel});

  factory PairingPayload.parse(String text) {
    final Object? decoded;
    try {
      decoded = jsonDecode(text.trim());
    } on FormatException {
      throw const PairingFormatException('not JSON');
    }
    if (decoded is! Map<String, Object?>) throw const PairingFormatException('not an object');
    return PairingPayload.fromJson(decoded);
  }

  factory PairingPayload.fromJson(Json json) {
    try {
      final int version = json.integer('v');
      if (version != 1 && version != 2) throw const PairingFormatException('unsupported version');
      final int port = json.integer('port');
      final String fingerprint = json.str('fp').toLowerCase();
      final List<String> hosts = json.strings('hosts').map((String h) => h.trim()).where((String h) => h.isNotEmpty).toList();
      final String code = json.str('code').trim().toUpperCase();
      return PairingPayload(
        name: (json.strOrNull('name') ?? 'Mac').trim(),
        port: port,
        fingerprint: fingerprint,
        hosts: hosts,
        code: code,
        tunnel: json['tunnel'] is Map<Object?, Object?> ? TunnelInfo.fromJson(json.object('tunnel')) : null,
      )..validate();
    } on FormatException catch (error) {
      throw PairingFormatException(error.message);
    }
  }

  final String name;
  final int port;
  final String fingerprint;
  final List<String> hosts;
  final String code;
  final TunnelInfo? tunnel;

  void validate() {
    if (port < 1 || port > 65535) {
      throw PairingFormatException.invalidField(PairingField.port);
    }
    if (!_fingerprintPattern.hasMatch(fingerprint)) {
      throw PairingFormatException.invalidField(PairingField.fingerprint);
    }
    if (hosts.isEmpty || hosts.any((String h) => !_hostPattern.hasMatch(h))) {
      throw PairingFormatException.invalidField(PairingField.host);
    }
    if (!_codePattern.hasMatch(code)) {
      throw PairingFormatException.invalidField(PairingField.code);
    }
    try {
      tunnel?.validate();
    } on FormatException catch (error) {
      throw PairingFormatException(error.message);
    }
  }
}
