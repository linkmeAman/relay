import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/errors/relay_failure.dart';
import '../data/account_models.dart';
import '../data/account_repository.dart';

class HomeData {
  const HomeData({required this.identity, required this.devices});

  final AccountIdentity identity;
  final List<RelayDevice> devices;
}

final homeControllerProvider =
    AsyncNotifierProvider.autoDispose<HomeController, HomeData>(
      HomeController.new,
      retry: (retryCount, error) => null,
    );

/// Loads whoami + devices for the home screen (UIA-039 states via AsyncValue).
class HomeController extends AsyncNotifier<HomeData> {
  @override
  Future<HomeData> build() {
    ref.watch(accountRepositoryProvider);
    return _load();
  }

  Future<HomeData> _load() async {
    final repository = ref.read(accountRepositoryProvider);
    final identity = await repository.whoami();
    final devices = await repository.devices();
    return HomeData(identity: identity, devices: devices);
  }

  Future<void> refresh() async {
    state = const AsyncValue.loading();
    state = await AsyncValue.guard(_load);
  }

  /// Returns a failure to display, or null on success.
  Future<RelayFailure?> revoke(String deviceId) async {
    try {
      await ref.read(accountRepositoryProvider).revokeDevice(deviceId);
      await refresh();
      return null;
    } on RelayFailure catch (failure) {
      return failure;
    } on Object {
      return const RelayFailure(RelayErrorCode.internal);
    }
  }
}
