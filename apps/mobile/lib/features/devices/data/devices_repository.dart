import 'package:flutter_riverpod/flutter_riverpod.dart';

import 'device_models.dart';

/// The account's signed-in devices (`design/15` §2), backed by the engine.
abstract class DevicesRepository {
  Future<List<RelayDevice>> list();

  Future<void> revoke(String deviceId);
}

final devicesRepositoryProvider = Provider<DevicesRepository>(
  (ref) => throw UnimplementedError(
    'DevicesRepository is provided by the bridge adapter',
  ),
);
