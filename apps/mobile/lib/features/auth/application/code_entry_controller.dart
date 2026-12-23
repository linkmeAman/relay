import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/errors/relay_failure.dart';
import '../data/auth_repository.dart';
import 'session_controller.dart';

/// What a 6-digit code is for (ADR-031).
enum CodePurpose {
  /// Verifies the email: sign-up step 4 and Verify email.
  verifyEmail,

  /// Resets the password: Forgot and Reset password.
  resetPassword,
}

/// One code screen's state (UIA-019): a verify or resend in flight, its
/// failure, and whether the code was accepted.
@immutable
class CodeEntryState {
  const CodeEntryState({
    this.busy = false,
    this.resending = false,
    this.failure,
    this.done = false,
  });

  final bool busy;
  final bool resending;
  final RelayFailure? failure;
  final bool done;
}

final codeEntryControllerProvider = NotifierProvider.autoDispose
    .family<CodeEntryController, CodeEntryState, CodePurpose>(
      CodeEntryController.new,
    );

/// Verifies a code and sends a new one, for one [CodePurpose]. Codes and
/// passwords are arguments only; they are never kept in state (SEC-001).
class CodeEntryController extends Notifier<CodeEntryState> {
  CodeEntryController(this.purpose);

  final CodePurpose purpose;

  @override
  CodeEntryState build() => const CodeEntryState();

  /// Checks [code] for [email] and sets [newPassword] with it. Verifying an
  /// email also claims [handle], or the handle the account asked for when it
  /// is null (ADR-051); a reset ignores it. Each try clears the last failure
  /// first, so a repeated wrong code is a new error.
  Future<bool> verify(
    String email,
    String code, {
    required String newPassword,
    String? handle,
  }) {
    if (state.busy || state.resending) return Future.value(false);
    return _run(busy: true, (repository, serverUrl) async {
      switch (purpose) {
        case CodePurpose.verifyEmail:
          await repository.verifyEmail(
            serverUrl: serverUrl,
            email: email,
            code: code,
            newPassword: newPassword,
            handle: handle,
          );
        case CodePurpose.resetPassword:
          await repository.resetPassword(
            serverUrl: serverUrl,
            email: email,
            code: code,
            newPassword: newPassword,
          );
      }
    });
  }

  /// Asks for a new code. The server answers the same whether or not the
  /// account exists (ADR-031).
  Future<bool> resend(String email) {
    if (state.busy || state.resending) return Future.value(false);
    return _run(busy: false, (repository, serverUrl) async {
      switch (purpose) {
        case CodePurpose.verifyEmail:
          await repository.resendVerification(
            serverUrl: serverUrl,
            email: email,
          );
        case CodePurpose.resetPassword:
          await repository.forgotPassword(serverUrl: serverUrl, email: email);
      }
    });
  }

  void clearFailure() {
    if (state.failure == null) return;
    state = CodeEntryState(
      busy: state.busy,
      resending: state.resending,
      done: state.done,
    );
  }

  Future<bool> _run(
    Future<void> Function(AuthRepository repository, String serverUrl) action, {
    required bool busy,
  }) async {
    // Capture everything the post-await paths need before the first await:
    // after dispose, reading `state` or `ref` may throw (cubic P2 :108).
    final wasDone = state.done;
    final repository = ref.read(authRepositoryProvider);
    final session = ref.read(sessionControllerProvider.notifier);
    void setState(CodeEntryState next) {
      if (ref.mounted) state = next;
    }

    setState(CodeEntryState(busy: busy, resending: !busy, done: wasDone));
    try {
      final serverUrl = await session.savedServerUrl();
      await action(repository, serverUrl);
      setState(CodeEntryState(done: busy || wasDone));
      return true;
    } on RelayFailure catch (failure) {
      setState(CodeEntryState(failure: failure, done: wasDone));
      return false;
    } on Object {
      setState(
        CodeEntryState(
          failure: const RelayFailure(RelayErrorCode.internal),
          done: wasDone,
        ),
      );
      return false;
    }
  }
}
