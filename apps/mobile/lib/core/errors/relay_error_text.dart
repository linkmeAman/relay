import '../l10n/app_localizations.dart';
import 'relay_failure.dart';

/// Maps a typed [RelayFailure] to localized text (UID-041). Raw engine or
/// server strings are never displayed, and the strings come from the screen's
/// `AppLocalizations` instead of a global (UID-014).
String relayFailureText(AppLocalizations l10n, RelayFailure failure) {
  switch (failure.code) {
    case RelayErrorCode.invalidCredentials:
      return l10n.errorInvalidCredentials;
    case RelayErrorCode.emailNotVerified:
      return l10n.errorEmailNotVerified;
    case RelayErrorCode.handleTaken:
      return l10n.errorHandleTaken;
    case RelayErrorCode.invalidToken:
      return l10n.errorInvalidToken;
    case RelayErrorCode.deviceLimit:
      return l10n.errorDeviceLimit;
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
    case RelayErrorCode.internal:
    case RelayErrorCode.unknown:
      return l10n.errorUnexpected;
  }
}

/// Whether retrying the same action could succeed (UID-017).
bool relayFailureRetryable(Object error) {
  if (error is! RelayFailure) return true;
  return switch (error.code) {
    RelayErrorCode.network ||
    RelayErrorCode.internal ||
    RelayErrorCode.unknown => true,
    _ => false,
  };
}
