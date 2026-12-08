import 'package:material_ui/material_ui.dart';

import '../tokens/relay_spacing.dart';

/// Loading state of an async screen (UID-017). The label is also the semantics
/// label so screen readers announce what is loading.
class RelayLoadingView extends StatelessWidget {
  const RelayLoadingView({super.key, required this.label});

  final String label;

  @override
  Widget build(BuildContext context) {
    return Center(
      child: Semantics(
        container: true,
        label: label,
        liveRegion: true,
        excludeSemantics: true,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            const CircularProgressIndicator(),
            const SizedBox(height: RelaySpacing.md),
            Text(label, textAlign: TextAlign.center),
          ],
        ),
      ),
    );
  }
}
