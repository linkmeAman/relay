import 'package:material_ui/material_ui.dart';

import '../motion/relay_motion.dart';
import '../tokens/relay_spacing.dart';
import 'relay_button.dart';
import 'relay_choice.dart';
import 'relay_sheet.dart';

/// One reason a [RelayReportSheet] offers: what the caller gets back, and the
/// words people read.
class RelayReportReason<T extends Object> {
  const RelayReportReason(this.value, this.label);

  final T value;
  final String label;
}

/// Asks for the reason of a report (`design/11` §10). It sends nothing: the
/// caller gets the reason, or null when the sheet was closed.
abstract final class RelayReportSheet {
  static Future<T?> show<T extends Object>(
    BuildContext context, {
    required String title,
    required String intro,
    required List<RelayReportReason<T>> reasons,
    required String nextLabel,
    required String cancelLabel,
  }) => RelaySheet.show<T>(
    context,
    title: title,
    child: _Reasons<T>(
      intro: intro,
      reasons: reasons,
      nextLabel: nextLabel,
      cancelLabel: cancelLabel,
    ),
  );
}

/// The reasons. A tap only marks one, so that everybody sees what they chose
/// before they go on.
class _Reasons<T extends Object> extends StatefulWidget {
  const _Reasons({
    required this.intro,
    required this.reasons,
    required this.nextLabel,
    required this.cancelLabel,
  });

  final String intro;
  final List<RelayReportReason<T>> reasons;
  final String nextLabel;
  final String cancelLabel;

  @override
  State<_Reasons<T>> createState() => _ReasonsState<T>();
}

class _ReasonsState<T extends Object> extends State<_Reasons<T>> {
  final GlobalKey _actions = GlobalKey();
  T? _reason;

  void _choose(T reason) {
    setState(() => _reason = reason);
    // On a small phone the way on and Cancel are below the edge.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final actions = _actions.currentContext;
      if (actions == null || !actions.mounted) return;
      Scrollable.ensureVisible(
        actions,
        alignmentPolicy: ScrollPositionAlignmentPolicy.keepVisibleAtEnd,
        duration: RelayMotion.of(actions, RelayMotion.short),
      );
    });
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final reason = _reason;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(
          widget.intro,
          style: theme.textTheme.bodyLarge?.copyWith(
            color: theme.colorScheme.onSurfaceVariant,
          ),
        ),
        const SizedBox(height: RelaySpacing.lg),
        for (final each in widget.reasons) ...[
          RelayChoiceRow(
            label: each.label,
            selected: each.value == reason,
            onTap: () => _choose(each.value),
          ),
          const SizedBox(height: RelaySpacing.sm),
        ],
        const SizedBox(height: RelaySpacing.sm),
        Column(
          key: _actions,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            RelayButton(
              label: widget.nextLabel,
              size: RelayButtonSize.large,
              expand: true,
              onPressed: reason == null
                  ? null
                  : () => Navigator.of(context).pop(reason),
            ),
            const SizedBox(height: RelaySpacing.xs),
            RelayButton(
              label: widget.cancelLabel,
              variant: RelayButtonVariant.text,
              expand: true,
              onPressed: () => Navigator.of(context).pop(),
            ),
          ],
        ),
      ],
    );
  }
}
