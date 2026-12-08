import 'package:material_ui/material_ui.dart';

import '../tokens/relay_spacing.dart';

/// Screen empty state (UID-017).
class RelayEmpty extends StatelessWidget {
  const RelayEmpty({super.key, required this.message});

  final String message;

  @override
  Widget build(BuildContext context) {
    return Column(
      children: [
        Icon(
          Icons.inbox_outlined,
          size: RelaySpacing.xxl,
          color: Theme.of(context).colorScheme.onSurfaceVariant,
        ),
        const SizedBox(height: RelaySpacing.sm),
        Text(message, textAlign: TextAlign.center),
      ],
    );
  }
}
