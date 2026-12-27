import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import 'text_room.dart';

/// The answers to a card. "Not for me" stays on the left and "I like it" on
/// the right in every language, like the swipe, and both have the same size
/// (ADR-066). Skipping is no answer: it is smaller, and left out when the
/// caller shows it elsewhere.
class AnswerButtons extends StatelessWidget {
  const AnswerButtons({
    super.key,
    required this.onPass,
    required this.onLike,
    this.onSkip,
    this.showSkip = true,
  });

  final VoidCallback? onPass;
  final VoidCallback? onLike;
  final VoidCallback? onSkip;
  final bool showSkip;

  static const double _maxWidth = 344;

  /// The height that the two answers take at [width].
  static double heightAt(
    BuildContext context,
    double width, {
    required bool showSkip,
  }) {
    final l10n = AppLocalizations.of(context);
    final share = math.min(width, _maxWidth) / (showSkip ? 3 : 2);
    final style = Theme.of(context).textTheme.titleSmall;
    return AnswerButton.answerSize +
        RelaySpacing.xs +
        math.max(
          textHeight(context, l10n.tasteNotForMe, style, share),
          textHeight(context, l10n.tasteLike, style, share),
        );
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final scheme = Theme.of(context).colorScheme;
    final liked = RelaySemanticColors.of(context).stepDone;
    return Center(
      heightFactor: 1,
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: _maxWidth),
        child: Row(
          textDirection: TextDirection.ltr,
          children: [
            Expanded(
              child: AnswerButton(
                label: l10n.tasteNotForMe,
                icon: Icons.close_rounded,
                fill: scheme.surface,
                on: scheme.onSurface,
                line: scheme.outline,
                onPressed: onPass,
              ),
            ),
            if (showSkip)
              Expanded(
                child: AnswerButton(
                  label: l10n.tasteSkip,
                  icon: Icons.arrow_forward_rounded,
                  size: RelaySize.touch,
                  fill: scheme.surfaceContainerHigh,
                  on: scheme.onSurfaceVariant,
                  onPressed: onSkip,
                ),
              ),
            Expanded(
              child: AnswerButton(
                label: l10n.tasteLike,
                icon: Icons.sentiment_very_satisfied_rounded,
                fill: liked.fill,
                on: liked.on,
                line: liked.on,
                onPressed: onLike,
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// A round button with its word below; both take the tap.
class AnswerButton extends StatefulWidget {
  const AnswerButton({
    super.key,
    required this.label,
    required this.icon,
    required this.fill,
    required this.on,
    required this.onPressed,
    this.line,
    this.size = answerSize,
  });

  static const double answerSize = 72;

  final String label;
  final IconData icon;
  final Color fill;
  final Color on;
  final Color? line;
  final double size;
  final VoidCallback? onPressed;

  @override
  State<AnswerButton> createState() => _AnswerButtonState();
}

class _AnswerButtonState extends State<AnswerButton> {
  bool _focused = false;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final enabled = widget.onPressed != null;
    final line = widget.line;
    final border = _focused
        ? RelaySemanticColors.of(context).focusRing
        : line ?? widget.fill;
    return MergeSemantics(
      child: Semantics(
        button: true,
        enabled: enabled,
        child: InkWell(
          onTap: widget.onPressed,
          onFocusChange: (focused) => setState(() => _focused = focused),
          borderRadius: BorderRadius.circular(RelayRadius.lg),
          child: Opacity(
            opacity: enabled ? 1 : 0.38,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                Container(
                  width: widget.size,
                  height: widget.size,
                  decoration: BoxDecoration(
                    color: widget.fill,
                    shape: BoxShape.circle,
                    border: Border.all(color: border, width: _focused ? 4 : 2),
                  ),
                  child: Icon(
                    widget.icon,
                    color: widget.on,
                    size: widget.size / 2,
                  ),
                ),
                const SizedBox(height: RelaySpacing.xs),
                Text(
                  widget.label,
                  textAlign: TextAlign.center,
                  style: theme.textTheme.titleSmall,
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
