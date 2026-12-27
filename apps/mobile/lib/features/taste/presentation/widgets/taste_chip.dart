import 'package:material_ui/material_ui.dart';

import '../../../../core/ui/components/relay_choice.dart';

/// A small choice. A chosen one gets a tick, not only another colour (UID-013).
class TasteChip extends StatelessWidget {
  const TasteChip({
    super.key,
    required this.label,
    required this.selected,
    required this.onTap,
  });

  final String label;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) =>
      RelayChoiceChip(label: label, selected: selected, onTap: onTap);
}
