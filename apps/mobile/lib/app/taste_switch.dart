import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// Build switch for the Memes area: `--dart-define=RELAY_TASTE=true`. Off by
/// default; when off there is no bottom bar and no `/memes` route. The Android
/// build then also gets its own app ID and name (ADR-069). iOS has no separate
/// test app, so there Memes stays off.
final tasteSwitchProvider = Provider<bool>(
  (ref) => tasteEnabled(
    const bool.fromEnvironment('RELAY_TASTE'),
    defaultTargetPlatform,
  ),
);

bool tasteEnabled(bool defined, TargetPlatform platform) =>
    defined && platform == TargetPlatform.android;
