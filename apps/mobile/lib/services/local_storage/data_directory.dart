import 'package:path_provider/path_provider.dart';

/// Resolves the private directory the engine keeps its SQLite database in
/// (CE-020).
typedef DataDirectory = Future<String> Function();

/// The directory the app uses. Everyone who configures the engine takes it from
/// here: another path would close the open database.
Future<String> applicationSupportDirectory() async {
  final directory = await getApplicationSupportDirectory();
  return directory.path;
}
