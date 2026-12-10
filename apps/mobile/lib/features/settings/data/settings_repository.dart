import 'package:flutter_riverpod/flutter_riverpod.dart';

import 'settings_models.dart';

/// Settings data (`design/15` §3), backed by the engine.
abstract class SettingsRepository {
  Future<TechnicalDetails> technicalDetails();
}

final settingsRepositoryProvider = Provider<SettingsRepository>(
  (ref) => throw UnimplementedError(
    'SettingsRepository is provided by the bridge adapter',
  ),
);
