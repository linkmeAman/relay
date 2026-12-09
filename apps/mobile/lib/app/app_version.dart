/// The version shown when the build passed no `RELAY_VERSION` (local and
/// debug builds).
const String appVersionFallback = 'dev';

/// The raw `--dart-define=RELAY_VERSION=<tag>` the release workflow passes
/// (ADR-033); empty when the build defines none.
const String _rawAppVersion = String.fromEnvironment('RELAY_VERSION');

/// The app version shown in Settings (`design/15` §3).
final String appVersion = resolveAppVersion(_rawAppVersion);

/// Resolves a raw `RELAY_VERSION` value: surrounding whitespace is dropped,
/// and a blank value falls back to [appVersionFallback].
String resolveAppVersion(String raw) {
  final trimmed = raw.trim();
  return trimmed.isEmpty ? appVersionFallback : trimmed;
}
