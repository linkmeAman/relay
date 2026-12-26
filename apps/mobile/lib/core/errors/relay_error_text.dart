import '../l10n/app_localizations.dart';
import 'relay_failure.dart';

/// Where a failure is shown, when the same code needs different text there
/// (`design/13` conventions, UID-041).
enum RelayErrorContext {
  /// Any screen without context-specific copy.
  general,

  /// Sign-up steps 1–3 (`design/13` §4.3).
  signUp,

  /// Sign in (`design/13` §5).
  signIn,

  /// The 6-digit code screens: sign-up step 4 and Verify email
  /// (`design/13` §4.4, §6).
  code,

  /// Forgot password (`design/13` §7).
  forgotPassword,

  /// Reset password (`design/13` §8).
  resetPassword,
}

/// Maps a typed [RelayFailure] to localized text (UID-041). Raw engine or
/// server strings are never displayed, and the strings come from the screen's
/// `AppLocalizations` instead of a global (UID-014). A transport failure names
/// the [serverAddress] the screen used, so the user can check the address and
/// the Wi-Fi. [context] picks the auth screens' wording, and a sign-up
/// `handle_taken` names the [handle] that was taken; on the code screens it
/// asks for another one instead (ADR-051).
String relayFailureText(
  AppLocalizations l10n,
  RelayFailure failure, {
  String? serverAddress,
  RelayErrorContext context = RelayErrorContext.general,
  String? handle,
}) {
  final address = serverAddress?.trim() ?? '';
  if (failure.code == RelayErrorCode.network && address.isNotEmpty) {
    return l10n.errorServerUnreachable(address);
  }
  if (failure.code == RelayErrorCode.handleTaken) {
    if (context == RelayErrorContext.code) return l10n.errorVerifyHandleTaken;
    final taken = handle?.trim() ?? '';
    return taken.isEmpty
        ? l10n.errorUsernameTaken
        : l10n.errorHandleTaken(taken);
  }
  if (context != RelayErrorContext.general) {
    final text = _authText(l10n, failure.code, context);
    if (text != null) return text;
  }
  switch (failure.code) {
    case RelayErrorCode.invalidCredentials:
      return l10n.errorInvalidCredentials;
    case RelayErrorCode.handleTaken:
      return l10n.errorUsernameTaken;
    case RelayErrorCode.invalidToken:
      return l10n.errorInvalidToken;
    case RelayErrorCode.invalidCode:
      return l10n.errorInvalidCode;
    case RelayErrorCode.deviceLimit:
      return l10n.errorDeviceLimit;
    case RelayErrorCode.rateLimited:
      return l10n.errorRateLimited;
    case RelayErrorCode.notFound:
      return l10n.errorNotFound;
    case RelayErrorCode.unauthorized:
    case RelayErrorCode.tokenReused:
    case RelayErrorCode.notSignedIn:
      return l10n.errorSessionEnded;
    case RelayErrorCode.network:
      return l10n.errorNetwork;
    case RelayErrorCode.invalidInput:
    case RelayErrorCode.invalidRequest:
      return l10n.errorInvalidInput;
    case RelayErrorCode.stale:
      return l10n.errorStale;
    case RelayErrorCode.storage:
      return l10n.errorStorage;
    // The server no longer sends this code (ADR-050).
    case RelayErrorCode.emailNotVerified:
    case RelayErrorCode.deletionUnavailable:
    case RelayErrorCode.chatNotConfigured:
    case RelayErrorCode.internal:
    case RelayErrorCode.unknown:
      return l10n.errorUnexpected;
  }
}

/// The auth screens' own wording (`design/13` §4–§8), or null to fall back
/// to the general text.
String? _authText(
  AppLocalizations l10n,
  RelayErrorCode code,
  RelayErrorContext context,
) {
  switch (code) {
    case RelayErrorCode.emailNotVerified:
    case RelayErrorCode.internal:
    case RelayErrorCode.unknown:
    case RelayErrorCode.chatNotConfigured:
      return l10n.errorGeneric;
    case RelayErrorCode.invalidRequest:
    case RelayErrorCode.invalidInput:
      return context == RelayErrorContext.resetPassword
          ? l10n.validationPasswordLength
          : l10n.errorCheckDetails;
    default:
      return null;
  }
}

/// Whether retrying the same action could succeed (UID-017).
bool relayFailureRetryable(Object error) {
  if (error is! RelayFailure) return true;
  return switch (error.code) {
    RelayErrorCode.network ||
    RelayErrorCode.chatNotConfigured ||
    RelayErrorCode.storage ||
    RelayErrorCode.internal ||
    RelayErrorCode.rateLimited ||
    RelayErrorCode.stale ||
    RelayErrorCode.unknown => true,
    _ => false,
  };
}
