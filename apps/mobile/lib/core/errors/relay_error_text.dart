import 'relay_failure.dart';

/// Maps a typed [RelayFailure] to user-facing text (UID-041). Raw engine or
/// server strings are never displayed.
String relayFailureText(RelayFailure failure) {
  switch (failure.code) {
    case RelayErrorCode.invalidCredentials:
      return 'Wrong handle or password.';
    case RelayErrorCode.emailNotVerified:
      return 'Verify your email before signing in.';
    case RelayErrorCode.handleTaken:
      return 'That handle is already taken.';
    case RelayErrorCode.invalidToken:
      return 'That token is invalid or has expired.';
    case RelayErrorCode.deviceLimit:
      return 'This account already has the maximum of 5 devices.';
    case RelayErrorCode.notFound:
      return 'No user matches that handle.';
    case RelayErrorCode.unauthorized:
    case RelayErrorCode.tokenReused:
    case RelayErrorCode.notSignedIn:
      return 'Your session has ended. Sign in again.';
    case RelayErrorCode.network:
      return 'Cannot reach the server. Check the address and your connection.';
    case RelayErrorCode.invalidInput:
    case RelayErrorCode.invalidRequest:
      return 'Check the values you entered.';
    case RelayErrorCode.internal:
    case RelayErrorCode.unknown:
      return 'Something went wrong. Try again.';
  }
}

/// Whether retrying the same action could succeed (UID-017).
bool relayFailureRetryable(Object error) {
  if (error is! RelayFailure) return true;
  return switch (error.code) {
    RelayErrorCode.network ||
    RelayErrorCode.internal ||
    RelayErrorCode.unknown =>
      true,
    _ => false,
  };
}
