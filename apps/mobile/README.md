# Relay mobile

APP1 supplies only generated bindings. APP2 owns the Flutter Android scaffold, features, secure-storage service, build script, and app tests.

| Folder | Responsibility |
|---|---|
| `lib/bridge/generated/` | Generated Dart FRB API and codecs. |
| `lib/bridge/generated/api/` | Generated account DTOs/commands and engine lifecycle facade. |

The canonical config is [`../../crates/relay-bridge/flutter_rust_bridge.yaml`](../../crates/relay-bridge/flutter_rust_bridge.yaml); generation instructions and sandbox setup are in the [bridge README](../../crates/relay-bridge/README.md). Never edit these generated files. No pubspec or runnable Flutter app is delivered by APP1.
