import 'package:material_ui/material_ui.dart';

import '../tokens/relay_spacing.dart';

/// Screen loading state (UID-017).
class RelayLoading extends StatelessWidget {
  const RelayLoading({super.key, this.label = 'Loading'});

  final String label;

  @override
  Widget build(BuildContext context) {
    return Semantics(
      label: label,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          const CircularProgressIndicator(),
          const SizedBox(height: RelaySpacing.md),
          Text(label),
        ],
      ),
    );
  }
}
