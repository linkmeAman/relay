import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/errors/relay_failure.dart';

/// Immutable submit state for one-shot forms (UIA-019).
class SubmitState {
  const SubmitState({this.busy = false, this.success = false, this.failure});

  final bool busy;
  final bool success;
  final RelayFailure? failure;
}

/// Drives one repository call and exposes busy/success/failure.
abstract class SubmitController extends Notifier<SubmitState> {
  @override
  SubmitState build() => const SubmitState();

  Future<bool> run(Future<void> Function() action) async {
    state = const SubmitState(busy: true);
    try {
      await action();
      state = const SubmitState(success: true);
      return true;
    } on RelayFailure catch (failure) {
      state = SubmitState(failure: failure);
      return false;
    } on Object {
      state = const SubmitState(
        failure: RelayFailure(RelayErrorCode.internal),
      );
      return false;
    }
  }
}
