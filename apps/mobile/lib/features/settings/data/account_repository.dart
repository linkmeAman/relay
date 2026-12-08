import 'package:flutter_riverpod/flutter_riverpod.dart';

import 'account_models.dart';

/// Account use cases backed by the Rust engine in APP3.
abstract class AccountRepository {
  Future<AccountIdentity> whoami();

  Future<List<RelayDevice>> devices();

  Future<void> revokeDevice(String deviceId);

  Future<UserLookup> lookup(String handle);
}

final accountRepositoryProvider = Provider<AccountRepository>(
  (ref) => throw UnimplementedError(
    'AccountRepository is provided by the bridge adapter (APP3)',
  ),
);
