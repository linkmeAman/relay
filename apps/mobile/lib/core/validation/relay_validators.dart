/// Field rules shared by the auth forms. They mirror the server rules so the
/// user is told locally what the server would reject (`APP3` §4).
abstract final class RelayValidators {
  /// The server rule for a handle: `^[a-z0-9_]{3,32}$`
  /// (`server/relay-server/src/modules/users/model.rs`, `model.rs:9`).
  static final RegExp handlePattern = RegExp(r'^[a-z0-9_]{3,32}$');

  static final RegExp _emailPattern = RegExp(r'^[\w.+-]+@[\w-]+(\.[\w-]+)+$');

  /// The server counts password length in Unicode characters (runes) and never
  /// trims it: 10 to 128.
  static const int passwordMinLength = 10;
  static const int passwordMaxLength = 128;

  static RelayFieldError? handle(String value) {
    if (value.isEmpty) return RelayFieldError.required;
    return handlePattern.hasMatch(value) ? null : RelayFieldError.handleFormat;
  }

  static RelayFieldError? email(String value) {
    if (value.isEmpty) return RelayFieldError.required;
    return _emailPattern.hasMatch(value) ? null : RelayFieldError.emailFormat;
  }

  static RelayFieldError? password(String value) {
    if (value.isEmpty) return RelayFieldError.required;
    final length = value.runes.length;
    return length < passwordMinLength || length > passwordMaxLength
        ? RelayFieldError.passwordLength
        : null;
  }

  /// Confirmation fields must equal the value they confirm.
  static RelayFieldError? confirmation(String value, String original) {
    if (value.isEmpty) return RelayFieldError.required;
    return value == original ? null : RelayFieldError.mismatch;
  }

  /// The handle field lower-cases its text as the user types.
  static String lowercasedHandle(String value) => value.toLowerCase();
}

/// What is wrong with one field. Screens map it to localized copy.
enum RelayFieldError {
  required,
  handleFormat,
  emailFormat,
  passwordLength,
  mismatch,
}
