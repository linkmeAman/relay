import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import 'text_room.dart';

enum _ButtonLayout { inline, iconAbove, stacked }

/// The answers to a card. "Not for me" stays on the left and "I like it" on
/// the right in every language when side by side, like the swipe, and both
/// always have the same size (ADR-066). With large text the icon stands above
/// the words inside each button as long as each single word fits; they stack
/// only when a word does not fit.
class AnswerButtons extends StatelessWidget {
  const AnswerButtons({super.key, required this.onPass, required this.onLike});

  final VoidCallback? onPass;
  final VoidCallback? onLike;

  static const double _maxWidth = 344;
  static const double _horizontalPadding = RelaySpacing.lg;
  static const double _verticalPadding = RelaySpacing.md;

  /// Room that a button needs beside its label.
  static const double _sides =
      _horizontalPadding * 2 + RelaySize.iconDense + RelaySpacing.sm;

  static TextStyle? _style(BuildContext context) =>
      Theme.of(context).textTheme.titleMedium;

  static _ButtonLayout _layoutFor(BuildContext context, double width) {
    final l10n = AppLocalizations.of(context);
    final style = _style(context);
    final rowWidth = math.min(width, _maxWidth);
    final half = (rowWidth - RelaySpacing.sm) / 2;
    final inlineText = math.max(0.0, half - _sides);
    if (textFits(context, l10n.tasteNotForMe, style, inlineText, lines: 1) &&
        textFits(context, l10n.tasteLike, style, inlineText, lines: 1)) {
      return _ButtonLayout.inline;
    }
    final aboveText = math.max(0.0, half - _horizontalPadding * 2);
    if (textFits(context, l10n.tasteNotForMe, style, aboveText, lines: 2) &&
        textFits(context, l10n.tasteLike, style, aboveText, lines: 2)) {
      return _ButtonLayout.iconAbove;
    }
    return _ButtonLayout.stacked;
  }

  static double _buttonHeight(
    BuildContext context,
    double rowWidth,
    _ButtonLayout layout,
  ) {
    final l10n = AppLocalizations.of(context);
    final style = _style(context);
    final buttonWidth = layout == _ButtonLayout.stacked
        ? rowWidth
        : (rowWidth - RelaySpacing.sm) / 2;
    final textWidth = math.max(
      0.0,
      buttonWidth -
          (layout == _ButtonLayout.iconAbove ? _horizontalPadding * 2 : _sides),
    );
    final label = math.max(
      textHeight(context, l10n.tasteNotForMe, style, textWidth),
      textHeight(context, l10n.tasteLike, style, textWidth),
    );
    final inner = layout == _ButtonLayout.iconAbove
        ? RelaySize.iconDense + RelaySpacing.xs + label
        : label;
    return math.max(RelaySize.buttonLarge, _verticalPadding * 2 + inner);
  }

  /// The height that the two answers take at [width].
  static double heightAt(BuildContext context, double width) {
    final rowWidth = math.min(width, _maxWidth);
    final layout = _layoutFor(context, rowWidth);
    final button = _buttonHeight(context, rowWidth, layout);
    return layout == _ButtonLayout.stacked
        ? button * 2 + RelaySpacing.sm
        : button;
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
        child: LayoutBuilder(
          builder: (context, constraints) {
            final layout = _layoutFor(context, constraints.maxWidth);
            final iconAbove = layout == _ButtonLayout.iconAbove;
            final minHeight = _buttonHeight(
              context,
              constraints.maxWidth,
              layout,
            );
            final pass = AnswerButton(
              label: l10n.tasteNotForMe,
              icon: Icons.close_rounded,
              fill: scheme.surface,
              on: scheme.onSurface,
              line: scheme.outline,
              minHeight: minHeight,
              iconAbove: iconAbove,
              onPressed: onPass,
            );
            final like = AnswerButton(
              label: l10n.tasteLike,
              icon: Icons.sentiment_very_satisfied_rounded,
              fill: liked.fill,
              on: liked.on,
              minHeight: minHeight,
              iconAbove: iconAbove,
              onPressed: onLike,
            );
            if (layout == _ButtonLayout.stacked) {
              return Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  like,
                  const SizedBox(height: RelaySpacing.sm),
                  pass,
                ],
              );
            }
            return IntrinsicHeight(
              child: Row(
                textDirection: TextDirection.ltr,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Expanded(child: pass),
                  const SizedBox(width: RelaySpacing.sm),
                  Expanded(child: like),
                ],
              ),
            );
          },
        ),
      ),
    );
  }
}

/// A pill button with icon and label inside; shows pressed state, focus ring
/// and disabled appearance while waiting for the picture.
class AnswerButton extends StatefulWidget {
  const AnswerButton({
    super.key,
    required this.label,
    required this.icon,
    required this.fill,
    required this.on,
    required this.onPressed,
    this.line,
    this.minHeight = RelaySize.buttonLarge,
    this.iconAbove = false,
  });

  final String label;
  final IconData icon;
  final Color fill;
  final Color on;
  final Color? line;
  final double minHeight;
  final bool iconAbove;
  final VoidCallback? onPressed;

  @override
  State<AnswerButton> createState() => _AnswerButtonState();
}

class _AnswerButtonState extends State<AnswerButton> {
  bool _focused = false;

  @override
  Widget build(BuildContext context) {
    final enabled = widget.onPressed != null;
    final line = widget.line;
    final style = Theme.of(context).textTheme.titleMedium
        ?.copyWith(color: widget.on);
    return MergeSemantics(
      child: Semantics(
        button: true,
        enabled: enabled,
        child: Opacity(
          opacity: enabled ? 1 : 0.38,
          child: CustomPaint(
            foregroundPainter: _focused
                ? _FocusRing(RelaySemanticColors.of(context).focusRing)
                : null,
            child: Material(
              color: widget.fill,
              shape: StadiumBorder(
                side: line == null ? BorderSide.none : BorderSide(color: line),
              ),
              clipBehavior: Clip.antiAlias,
              child: InkWell(
                onTap: widget.onPressed,
                onFocusChange: (focused) => setState(() => _focused = focused),
                splashColor: widget.on.withValues(alpha: 0.12),
                highlightColor: widget.on.withValues(alpha: 0.08),
                child: ConstrainedBox(
                  constraints: BoxConstraints(
                    minWidth: RelaySize.touch,
                    minHeight: widget.minHeight,
                  ),
                  child: Padding(
                    padding: const EdgeInsets.symmetric(
                      horizontal: AnswerButtons._horizontalPadding,
                      vertical: AnswerButtons._verticalPadding,
                    ),
                    child: Center(
                      child: widget.iconAbove
                          ? Column(
                              mainAxisSize: MainAxisSize.min,
                              mainAxisAlignment: MainAxisAlignment.center,
                              children: [
                                Icon(
                                  widget.icon,
                                  color: widget.on,
                                  size: RelaySize.iconDense,
                                ),
                                const SizedBox(height: RelaySpacing.xs),
                                Text(
                                  widget.label,
                                  textAlign: TextAlign.center,
                                  style: style,
                                ),
                              ],
                            )
                          : Row(
                              mainAxisSize: MainAxisSize.min,
                              mainAxisAlignment: MainAxisAlignment.center,
                              children: [
                                Icon(
                                  widget.icon,
                                  color: widget.on,
                                  size: RelaySize.iconDense,
                                ),
                                const SizedBox(width: RelaySpacing.sm),
                                Flexible(
                                  child: Text(
                                    widget.label,
                                    textAlign: TextAlign.center,
                                    style: style,
                                  ),
                                ),
                              ],
                            ),
                    ),
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _FocusRing extends CustomPainter {
  const _FocusRing(this.color);

  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final rect = (Offset.zero & size).inflate(3);
    canvas.drawRRect(
      RRect.fromRectAndRadius(rect, Radius.circular(rect.height / 2)),
      Paint()
        ..color = color
        ..style = PaintingStyle.stroke
        ..strokeWidth = 2,
    );
  }

  @override
  bool shouldRepaint(_FocusRing oldDelegate) => color != oldDelegate.color;
}
