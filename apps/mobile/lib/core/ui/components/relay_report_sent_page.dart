import 'package:material_ui/material_ui.dart';

import '../tokens/relay_semantic_colors.dart';
import '../tokens/relay_size.dart';
import '../tokens/relay_spacing.dart';
import 'relay_button.dart';
import 'relay_scaffold.dart';
import 'relay_section.dart';

/// The page after a report (`design/11` §10): what happened in [body], and in
/// [lines] what comes next, each with its icon. It knows nothing about who was
/// reported; the caller shows it only once the server has answered.
class RelayReportSentPage extends StatelessWidget {
  const RelayReportSentPage({
    super.key,
    required this.heading,
    required this.body,
    required this.lines,
    required this.actionLabel,
    required this.onAction,
    this.title,
    this.topBanner,
  });

  final String heading;
  final String body;
  final List<(IconData, String)> lines;
  final String actionLabel;
  final VoidCallback onAction;

  /// In the app bar.
  final String? title;
  final Widget? topBanner;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colour = theme.colorScheme.onSurfaceVariant;
    final done = RelaySemanticColors.of(context).stepDone;
    return RelayScaffold(
      title: title,
      topBanner: topBanner,
      bottomBar: RelayButton(
        label: actionLabel,
        size: RelayButtonSize.large,
        expand: true,
        onPressed: onAction,
      ),
      child: Column(
        children: [
          const SizedBox(height: RelaySpacing.xl),
          CircleAvatar(
            radius: RelaySize.touch,
            backgroundColor: done.fill,
            child: Icon(
              Icons.check_rounded,
              size: RelaySize.touch,
              color: done.on,
            ),
          ),
          const SizedBox(height: RelaySpacing.lg),
          Semantics(
            header: true,
            child: Text(
              heading,
              textAlign: TextAlign.center,
              style: theme.textTheme.headlineMedium,
            ),
          ),
          const SizedBox(height: RelaySpacing.sm),
          Text(
            body,
            textAlign: TextAlign.center,
            style: theme.textTheme.bodyLarge?.copyWith(color: colour),
          ),
          const SizedBox(height: RelaySpacing.xl),
          RelaySection(
            children: [for (final (icon, text) in lines) _Line(icon, text)],
          ),
        ],
      ),
    );
  }
}

class _Line extends StatelessWidget {
  const _Line(this.icon, this.text);

  final IconData icon;
  final String text;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.all(RelaySpacing.lg),
      child: Row(
        children: [
          Icon(icon, color: theme.colorScheme.onSurfaceVariant),
          const SizedBox(width: RelaySpacing.md),
          Expanded(child: Text(text, style: theme.textTheme.bodyLarge)),
        ],
      ),
    );
  }
}
