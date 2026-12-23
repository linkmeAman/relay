import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/errors/relay_failure.dart';
import '../data/auth_repository.dart';
import 'session_controller.dart';

/// Where sign-up is (`design/13` §4): the three form steps, the code step,
/// then verified.
enum SignUpPhase { form, code, verified }

/// Sign-up's screen state (UIA-019, UID-035). The password is deliberately
/// absent: it lives only in the screens' `TextEditingController`s and is
/// passed straight through to [SignUpController.register] and
/// [SignUpController.signIn] (UID-034, UID-044).
@immutable
class SignUpState {
  const SignUpState({
    this.step = 1,
    this.phase = SignUpPhase.form,
    this.handle = '',
    this.email = '',
    this.busy = false,
    this.failure,
    this.forward = true,
  });

  /// How many form steps come before the code (`RelayStepProgress`).
  static const int formSteps = 3;

  /// The form step, 1 to [formSteps].
  final int step;
  final SignUpPhase phase;
  final String handle;
  final String email;
  final bool busy;
  final RelayFailure? failure;

  /// Whether the last step change moved forward, so the shared-axis
  /// transition plays the right way (`design/13` §4).
  final bool forward;

  SignUpState copyWith({
    int? step,
    SignUpPhase? phase,
    String? handle,
    String? email,
    bool? busy,
    RelayFailure? failure,
    bool clearFailure = false,
    bool? forward,
  }) {
    return SignUpState(
      step: step ?? this.step,
      phase: phase ?? this.phase,
      handle: handle ?? this.handle,
      email: email ?? this.email,
      busy: busy ?? this.busy,
      failure: clearFailure ? null : (failure ?? this.failure),
      forward: forward ?? this.forward,
    );
  }

  /// Never prints the email either (SEC-001).
  @override
  String toString() =>
      'SignUpState(step: $step, phase: ${phase.name}, busy: $busy, '
      'failure: ${failure?.code.wire})';
}

final signUpControllerProvider =
    NotifierProvider.autoDispose<SignUpController, SignUpState>(
      SignUpController.new,
    );

/// Drives the four sign-up steps on one route (`design/13` §4).
class SignUpController extends Notifier<SignUpState> {
  @override
  SignUpState build() => const SignUpState();

  /// Step 1 → 2.
  void submitHandle(String handle) {
    state = state.copyWith(
      handle: handle,
      step: 2,
      forward: true,
      clearFailure: true,
    );
  }

  /// Step 2 → 3.
  void submitEmail(String email) {
    state = state.copyWith(
      email: email,
      step: 3,
      forward: true,
      clearFailure: true,
    );
  }

  /// The previous form step; step 1 stays.
  void back() {
    if (state.step <= 1 || state.phase != SignUpPhase.form) return;
    state = state.copyWith(
      step: state.step - 1,
      forward: false,
      clearFailure: true,
    );
  }

  /// Asks for the account with [password], which is provisional: verifying
  /// the email replaces it (`design/13` §4.3, ADR-051). On `202` the code
  /// step begins; `handle_taken` returns to step 1 with the failure.
  Future<bool> register(String password) async {
    if (state.busy || state.phase != SignUpPhase.form) return false;
    // Capture everything post-await paths need before the first await: this
    // notifier is autoDispose, so reading `state` or `ref` after dispose
    // throws.
    final handle = state.handle;
    final email = state.email;
    final repository = ref.read(authRepositoryProvider);
    final session = ref.read(sessionControllerProvider.notifier);
    state = state.copyWith(busy: true, clearFailure: true);
    try {
      final serverUrl = await session.savedServerUrl();
      if (!ref.mounted) return false;
      await repository.register(
        serverUrl: serverUrl,
        handle: handle,
        email: email,
        password: password,
      );
      if (ref.mounted) {
        state = state.copyWith(
          busy: false,
          phase: SignUpPhase.code,
          forward: true,
        );
      }
      return true;
    } on RelayFailure catch (failure) {
      _fail(failure);
      return false;
    } on Object {
      _fail(const RelayFailure(RelayErrorCode.internal));
      return false;
    }
  }

  void _fail(RelayFailure failure) {
    if (!ref.mounted) return;
    state = failure.code == RelayErrorCode.handleTaken
        ? state.copyWith(busy: false, step: 1, forward: false, failure: failure)
        : state.copyWith(busy: false, failure: failure);
  }

  /// The code was accepted (`design/13` §4.5).
  void markVerified() {
    state = state.copyWith(phase: SignUpPhase.verified, clearFailure: true);
  }

  /// Signs in automatically after verification, with exactly the [handle]
  /// and [password] that request sent (ADR-051); true when the session is
  /// signed in.
  Future<bool> signIn({
    required String handle,
    required String password,
  }) async {
    final session = ref.read(sessionControllerProvider.notifier);
    try {
      final serverUrl = await session.savedServerUrl();
      return await session.login(
        serverUrl: serverUrl,
        handle: handle,
        password: password,
      );
    } on Object {
      // A secure-store read failure used to escape here, skipping the
      // password clearing and sign-in fallback in `_onVerified`.
      return false;
    }
  }

  /// "Wrong email? Start over": step 1 with nothing filled in.
  void startOver() {
    state = const SignUpState(forward: false);
  }
}
