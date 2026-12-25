import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

/// The texts people can see: not the keys, the `@key` descriptions or the
/// names of ICU placeholders such as `{handle}`.
Map<String, String> _shownTexts() {
  final arb = jsonDecode(
    File('lib/core/l10n/app_en.arb').readAsStringSync(),
  ) as Map<String, dynamic>;
  return {
    for (final MapEntry(:key, :value) in arb.entries)
      if (!key.startsWith('@') && value is String)
        key: value.replaceAll(RegExp(r'\{\s*\w+\s*(?=[},])'), '{'),
  };
}

void main() {
  test('shown texts say username, never handle', () {
    final texts = _shownTexts();
    expect(texts, isNotEmpty);

    final handle = RegExp(r'\bhandles?\b', caseSensitive: false);
    expect({
      for (final MapEntry(:key, :value) in texts.entries)
        if (handle.hasMatch(value)) key: value,
    }, isEmpty);
  });
}
