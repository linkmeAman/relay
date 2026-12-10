import 'package:flutter/services.dart';

import '../../application/auth_field_rules.dart';

/// The username fields' input rule (`design/13` §4.1, §5): letters, numbers
/// and `_` only, lower-cased as typed, at most 32 characters. A pasted
/// `@alice` becomes `alice`.
class HandleInputFormatter extends TextInputFormatter {
  const HandleInputFormatter();

  static final RegExp _disallowed = RegExp('[^a-zA-Z0-9_]');

  @override
  TextEditingValue formatEditUpdate(
    TextEditingValue oldValue,
    TextEditingValue newValue,
  ) {
    var text = newValue.text.replaceAll(_disallowed, '').toLowerCase();
    if (text.length > AuthFieldRules.handleMaxLength) {
      text = text.substring(0, AuthFieldRules.handleMaxLength);
    }
    if (text == newValue.text) return newValue;
    int mapOffset(int offset) {
      if (offset < 0) return offset;
      return newValue.text
          .substring(0, offset)
          .replaceAll(_disallowed, '')
          .length
          .clamp(0, text.length);
    }

    return TextEditingValue(
      text: text,
      selection: newValue.selection.copyWith(
        baseOffset: mapOffset(newValue.selection.baseOffset),
        extentOffset: mapOffset(newValue.selection.extentOffset),
      ),
    );
  }
}
