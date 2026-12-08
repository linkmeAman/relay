import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/errors/relay_failure.dart';
import '../data/account_models.dart';
import '../data/account_repository.dart';

class LookupState {
  const LookupState({
    this.busy = false,
    this.result,
    this.notFound = false,
    this.failure,
  });

  final bool busy;
  final UserLookup? result;
  final bool notFound;
  final RelayFailure? failure;
}

final lookupControllerProvider =
    NotifierProvider.autoDispose<LookupController, LookupState>(
  LookupController.new,
);

class LookupController extends Notifier<LookupState> {
  @override
  LookupState build() => const LookupState();

  Future<void> lookup(String handle) async {
    state = const LookupState(busy: true);
    try {
      final result = await ref.read(accountRepositoryProvider).lookup(handle);
      state = LookupState(result: result);
    } on RelayFailure catch (failure) {
      state = failure.code == RelayErrorCode.notFound
          ? const LookupState(notFound: true)
          : LookupState(failure: failure);
    } on Object {
      state = const LookupState(
        failure: RelayFailure(RelayErrorCode.internal),
      );
    }
  }

  void clear() => state = const LookupState();
}
