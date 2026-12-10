import 'package:material_ui/material_ui.dart';

import '../../l10n/app_localizations.dart';
import '../tokens/relay_radius.dart';
import '../tokens/relay_size.dart';
import '../tokens/relay_spacing.dart';

/// Pill-shaped search input (`design/11` §2): 48 dp, `surfaceContainerHigh`
/// fill, a leading search icon, an optional prefix such as `@`, and a clear
/// button (tooltip "Clear") while it holds text.
class RelaySearchField extends StatefulWidget {
  const RelaySearchField({
    super.key,
    required this.controller,
    required this.hint,
    this.prefixText,
    this.onChanged,
    this.onSubmitted,
    this.enabled = true,
    this.autofocus = true,
  });

  final TextEditingController controller;
  final String hint;
  final String? prefixText;
  final ValueChanged<String>? onChanged;
  final ValueChanged<String>? onSubmitted;
  final bool enabled;
  final bool autofocus;

  @override
  State<RelaySearchField> createState() => _RelaySearchFieldState();
}

class _RelaySearchFieldState extends State<RelaySearchField> {
  @override
  void initState() {
    super.initState();
    widget.controller.addListener(_rebuild);
  }

  @override
  void didUpdateWidget(RelaySearchField oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.controller != widget.controller) {
      oldWidget.controller.removeListener(_rebuild);
      widget.controller.addListener(_rebuild);
    }
  }

  @override
  void dispose() {
    widget.controller.removeListener(_rebuild);
    super.dispose();
  }

  void _rebuild() => setState(() {});

  void _clear() {
    widget.controller.clear();
    widget.onChanged?.call('');
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final pill = OutlineInputBorder(
      borderRadius: BorderRadius.circular(RelayRadius.pill),
      borderSide: BorderSide.none,
    );
    return TextField(
      controller: widget.controller,
      enabled: widget.enabled,
      autofocus: widget.autofocus,
      onChanged: widget.onChanged,
      onSubmitted: widget.onSubmitted,
      textInputAction: TextInputAction.search,
      autocorrect: false,
      style: theme.textTheme.bodyLarge,
      decoration: InputDecoration(
        hintText: widget.hint,
        prefixText: widget.prefixText,
        filled: true,
        fillColor: scheme.surfaceContainerHigh,
        constraints: const BoxConstraints(minHeight: RelaySize.touch),
        contentPadding: const EdgeInsets.symmetric(
          horizontal: RelaySpacing.lg,
          vertical: RelaySpacing.md,
        ),
        border: pill,
        enabledBorder: pill,
        focusedBorder: pill.copyWith(
          borderSide: BorderSide(color: scheme.primary, width: 2),
        ),
        prefixIcon: Icon(
          Icons.search_rounded,
          size: RelaySize.icon,
          color: scheme.onSurfaceVariant,
        ),
        suffixIcon: widget.controller.text.isEmpty
            ? null
            : IconButton(
                tooltip: AppLocalizations.of(context).a11yClear,
                icon: const Icon(Icons.close_rounded),
                onPressed: widget.enabled ? _clear : null,
              ),
      ),
    );
  }
}
