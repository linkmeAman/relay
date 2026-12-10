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

  /// Verifies the email with the six-digit code from the email (ADR-031).
  Future<void> verifyEmail({
    required String serverUrl,
    required String email,
    required String code,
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
  Future<StoredSession> restore({
    required String serverUrl,
    required StoredSession session,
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

  Future<void> logout({
    required String serverUrl,
    required StoredSession session,
  });
}

final authRepositoryProvider = Provider<AuthRepository>(
  (ref) => throw UnimplementedError(
    'AuthRepository is provided by the bridge adapter (APP3)',
  ),
);
