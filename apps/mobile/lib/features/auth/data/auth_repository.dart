import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../services/secure_storage/session_store.dart';

/// Account/authentication use cases backed by the Rust engine in APP3.
/// APP2 ships only the interface; every method fails with [RelayFailure] on
/// server errors and returns immutable models.
abstract class AuthRepository {
  Future<void> register({
    required String serverUrl,
    required String handle,
    required String email,
    required String password,
  });

  /// Verifies the email with the six-digit code from the email and sets
  /// [newPassword] as the sign-in password in the same step (ADR-051).
  /// [handle] is the username to claim; without it the server claims the one
  /// the account asked for. `handle_taken` changes nothing and leaves the
  /// code usable.
  Future<void> verifyEmail({
    required String serverUrl,
    required String email,
    required String code,
    required String newPassword,
    String? handle,
  });

  /// Asks for a new code; the server never reveals whether the account exists.
  Future<void> resendVerification({
    required String serverUrl,
    required String email,
  });

  Future<StoredSession> login({
    required String serverUrl,
    required String handle,
    required String password,
    required String platform,
    String? deviceName,
  });

  /// Refreshes an existing session on app start and returns the rotated one.
  /// [isCurrent] is asked right before the engine gets the session: the caller
  /// may have given up meanwhile, and the engine may hold another account.
  Future<StoredSession> restore({
    required String serverUrl,
    required StoredSession session,
    required bool Function() isCurrent,
  });

  Future<void> forgotPassword({
    required String serverUrl,
    required String email,
  });

  Future<void> resetPassword({
    required String serverUrl,
    required String email,
    required String code,
    required String newPassword,
  });

  /// The session the engine holds right now, without a network call; null
  /// when it holds none. Credential-free (UID-044).
  Future<SessionIdentity?> signedInIdentity();

  /// True when the server confirmed deletion; false when its outcome is unknown.
  Future<bool> deleteAccount(String password);

  /// Revokes this device's session on the server. The engine holds the
  /// credentials, so none pass through here (UID-044). It is refused with
  /// `not_signed_in`, and does nothing, when the engine holds another session
  /// than [sessionId]: a late call must not end the next one.
  Future<void> logout({required String serverUrl, required String sessionId});

  /// Signs out [sessionId] in the running engine like [logout], without starting
  /// the engine. For a sign-out that can't use [logout], because the server address
  /// is unreadable: only the engine's own sign-out removes the drafts (ADR-061).
  Future<void> signOutRunningEngine({required String sessionId});
}

final authRepositoryProvider = Provider<AuthRepository>(
  (ref) => throw UnimplementedError(
    'AuthRepository is provided by the bridge adapter (APP3)',
  ),
);
