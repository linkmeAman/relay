import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/errors/relay_failure.dart';
import '../data/device_models.dart';
import '../data/devices_repository.dart';

final devicesControllerProvider =
    AsyncNotifierProvider.autoDispose<DevicesController, List<RelayDevice>>(
      DevicesController.new,
      retry: (retryCount, error) => null,
    );

/// Loads the account's devices and revokes other ones (UIA-039 states via
/// AsyncValue).
class DevicesController extends AsyncNotifier<List<RelayDevice>> {
  @override
  Future<List<RelayDevice>> build() {
    ref.watch(devicesRepositoryProvider);
    return _load();
  }

  Future<List<RelayDevice>> _load() =>
      ref.read(devicesRepositoryProvider).list();

  Future<void> refresh() async {
    state = const AsyncValue.loading();
    state = await AsyncValue.guard(_load);
  }

  /// Signs another device out, then re-lists in place: the list stays on
  /// screen instead of dropping back to loading, so the revoked row can
  /// animate out (`design/15` §2). Returns a failure to display, or null on
  /// success.
  Future<RelayFailure?> revoke(String deviceId) async {
    try {
      await ref.read(devicesRepositoryProvider).revoke(deviceId);
      state = await AsyncValue.guard(_load);
      return null;
    } on RelayFailure catch (failure) {
      return failure;
    } on Object {
      return const RelayFailure(RelayErrorCode.internal);
    }
  }
}
