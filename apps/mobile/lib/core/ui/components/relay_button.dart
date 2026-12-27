import 'package:material_ui/material_ui.dart';

import '../../l10n/app_localizations.dart';
import '../tokens/relay_size.dart';
import '../tokens/relay_semantic_colors.dart';
import '../tokens/relay_spacing.dart';
import '../tokens/relay_typography.dart';

enum RelayButtonVariant { primary, tonal, outlined, text, destructive }

enum RelayButtonSize { regular, large }

/// The one button of the design system (`design/11` §1, UID-005).
///
/// Pill shaped, 48 dp tall ([RelayButtonSize.regular]) or 56 dp for the auth
/// hero action ([RelayButtonSize.large]). While [loading] it ignores taps, swaps
/// its content for an 18 dp spinner without changing width, and tells screen
/// readers it is busy (UID-017). Press feedback is the ink ripple only.
class RelayButton extends StatefulWidget {
  const RelayButton({
    super.key,
    required this.label,
    this.onPressed,
    this.loading = false,
    this.variant = RelayButtonVariant.primary,
    this.size = RelayButtonSize.regular,
    this.icon,
    this.expand = false,
    this.explanation,
  });

  final String label;
  final VoidCallback? onPressed;
  final bool loading;
  final RelayButtonVariant variant;
  final RelayButtonSize size;
  final IconData? icon;
  final String? explanation;

  /// Full width when true.
  final bool expand;

  @override
  State<RelayButton> createState() => _RelayButtonState();
}

class _RelayButtonState extends State<RelayButton> {
  final GlobalKey _contentKey = GlobalKey();
  double? _frozenWidth;
  bool _focused = false;

  @override
  void didUpdateWidget(RelayButton oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.loading && !oldWidget.loading) {
      // Freeze the width the label had, so the button does not jump.
      final box = _contentKey.currentContext?.findRenderObject() as RenderBox?;
      _frozenWidth = box != null && box.hasSize ? box.size.width : null;
    } else if (!widget.loading) {
      _frozenWidth = null;
    }
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final large = widget.size == RelayButtonSize.large;
    final height = large ? RelaySize.buttonLarge : RelaySize.buttonRegular;
    final textStyle = large
        ? RelayTypography.labelLarge.copyWith(fontSize: 16)
        : RelayTypography.labelLarge;
    final enabled = !widget.loading && widget.onPressed != null;

    final Widget content;
    if (widget.loading) {
      content = SizedBox(
        width: _frozenWidth,
        child: const Center(
          widthFactor: 1,
          child: SizedBox.square(
            dimension: RelaySize.spinner,
            child: CircularProgressIndicator(strokeWidth: 2),
          ),
        ),
      );
    } else {
      content = Row(
        key: _contentKey,
        mainAxisSize: MainAxisSize.min,
        mainAxisAlignment: MainAxisAlignment.center,
        children: [
          if (widget.icon != null) ...[
            Icon(widget.icon, size: RelaySize.iconDense),
            const SizedBox(width: RelaySpacing.sm),
          ],
          Flexible(child: Text(widget.label, textAlign: TextAlign.center)),
        ],
      );
    }

    final style = ButtonStyle(
      minimumSize: WidgetStatePropertyAll(Size(RelaySize.touch, height)),
      textStyle: WidgetStatePropertyAll(textStyle),
    );
    final onPressed = enabled ? widget.onPressed : null;
    final Widget button = switch (widget.variant) {
      RelayButtonVariant.primary => FilledButton(
        onPressed: onPressed,
        style: style,
        child: content,
      ),
      RelayButtonVariant.tonal => FilledButton.tonal(
        onPressed: onPressed,
        style: style.merge(
          FilledButton.styleFrom(
            backgroundColor: scheme.primaryContainer,
            foregroundColor: scheme.onPrimaryContainer,
          ),
        ),
        child: content,
      ),
      RelayButtonVariant.destructive => FilledButton(
        onPressed: onPressed,
        style: style.merge(
          FilledButton.styleFrom(
            backgroundColor: scheme.error,
            foregroundColor: scheme.onError,
          ),
        ),
        child: content,
      ),
      RelayButtonVariant.text => TextButton(
        onPressed: onPressed,
        style: style,
        child: content,
      ),
      _ => OutlinedButton(onPressed: onPressed, style: style, child: content),
    };

    final loading = widget.loading;
    final control = Semantics(
      // Busy: one button node that keeps the label and announces itself;
      // the spinner adds no node of its own.
      container: loading,
      button: loading ? true : null,
      enabled: loading ? false : null,
      label: loading ? widget.label : null,
      value: loading ? AppLocalizations.of(context).a11yInProgress : null,
      liveRegion: loading ? true : null,
      excludeSemantics: loading,
      child: SizedBox(
        width: widget.expand ? double.infinity : null,
        child: ConstrainedBox(
          constraints: BoxConstraints(
            minWidth: RelaySize.touch,
            minHeight: height,
          ),
          child: Focus(
            canRequestFocus: false,
            onFocusChange: (focused) => setState(() => _focused = focused),
            child: CustomPaint(
              foregroundPainter: _focused
                  ? _FocusRing(RelaySemanticColors.of(context).focusRing)
                  : null,
              child: button,
            ),
          ),
        ),
      ),
    );
    final explanation = widget.explanation;
    if (explanation == null) return control;
    return MergeSemantics(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          control,
          const SizedBox(height: RelaySpacing.xs),
          // A node of its own, so that it is read after the label.
          Semantics(
            container: true,
            child: Text(
              explanation,
              textAlign: TextAlign.center,
              style: Theme.of(context).textTheme.bodySmall
                  ?.copyWith(color: scheme.onSurfaceVariant),
            ),
          ),
        ],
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
