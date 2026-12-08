import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import 'app/app.dart';

/// Bootstrap only (UIA-001). The engine handle is wired by APP3.
void main() {
  runApp(const ProviderScope(child: RelayApp()));
}
