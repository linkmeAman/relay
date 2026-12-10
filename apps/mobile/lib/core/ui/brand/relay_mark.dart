import 'dart:ui' show PathMetric;

import 'package:material_ui/material_ui.dart';

import '../motion/relay_motion.dart';

/// The Relay brand mark: a lowercase "r" whose shoulder throws a dot forward,
/// the baton (`design/16` §1, `design/10` §10). It is not a Material icon.
///
/// [size] is the side of the 108-unit icon viewport, not of the glyph: at
/// `size: 288` the glyph is about 128 dp wide, exactly like the native splash.
/// With [tight] the glyph's own bounds fill [size] instead (for the wordmark).
/// With [animate] the arc draws in and the dot lands over `RelayMotion.hero`,
/// once; under reduced motion it is drawn complete (UID-012). Decorative, so
/// it is excluded from semantics; the text next to it carries the meaning.
class RelayMark extends StatefulWidget {
  const RelayMark({
    super.key,
    required this.size,
    this.color,
    this.animate = false,
    this.tight = false,
  });

  final double size;

  /// Defaults to the theme's `primary`.
  final Color? color;
  final bool animate;
  final bool tight;

  @override
  State<RelayMark> createState() => _RelayMarkState();
}

class _RelayMarkState extends State<RelayMark>
    with SingleTickerProviderStateMixin {
  AnimationController? _controller;
  bool _settled = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _syncAnimation();
  }

  @override
  void didUpdateWidget(RelayMark oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.animate && !oldWidget.animate) {
      _settled = false;
      if (!RelayMotion.reduced(context)) {
        _controller?.forward(from: 0);
      }
    }
    _syncAnimation();
  }

  void _syncAnimation() {
    if (!widget.animate || RelayMotion.reduced(context)) {
      _controller?.stop();
      _controller?.value = 1;
      // An animate: true mark shown complete under reduced motion must not
      // replay if reduced motion is later turned off.
      _settled = widget.animate;
    } else if (!_settled) {
      _settled = true;
      _controller ??= AnimationController(
        vsync: this,
        duration: RelayMotion.hero,
      )..forward();
    }
  }

  @override
  void dispose() {
    _controller?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final color = widget.color ?? Theme.of(context).colorScheme.primary;
    final controller = _controller;
    Widget paint(double progress) => CustomPaint(
      size: Size.square(widget.size),
      painter: RelayMarkPainter(
        color: color,
        progress: progress,
        tight: widget.tight,
      ),
    );
    return ExcludeSemantics(
      child: SizedBox.square(
        dimension: widget.size,
        child: controller == null
            ? paint(1)
            : AnimatedBuilder(
                animation: controller,
                builder: (context, _) =>
                    paint(RelayMotion.standard.transform(controller.value)),
              ),
      ),
    );
  }
}

/// Paints the mark geometry of `design/16` §1, scaled from the 108-unit
/// viewport (the stroke scales too).
class RelayMarkPainter extends CustomPainter {
  const RelayMarkPainter({
    required this.color,
    this.progress = 1,
    this.tight = false,
  });

  final Color color;

  /// 0…1: the share of the stroke drawn; the dot lands in the last 30%.
  final double progress;
  final bool tight;

  static const double viewport = 108;
  static const double stroke = 13;
  static const Offset dotCenter = Offset(71, 38);
  static const double dotRadius = 7.5;

  /// The glyph's bounds inside the viewport, including stroke caps.
  static const Rect glyphBounds = Rect.fromLTRB(30, 30.5, 78.5, 77.5);

  static Path strokePath() {
    return Path()
      ..moveTo(36.5, 71)
      ..lineTo(36.5, 41)
      ..moveTo(36.5, 56)
      ..cubicTo(36.5, 45, 43.5, 38, 54, 38);
  }

  @override
  void paint(Canvas canvas, Size size) {
    canvas.save();
    if (tight) {
      final scale =
          size.shortestSide /
          (glyphBounds.width > glyphBounds.height
              ? glyphBounds.width
              : glyphBounds.height);
      canvas.translate(
        (size.width - glyphBounds.width * scale) / 2,
        (size.height - glyphBounds.height * scale) / 2,
      );
      canvas.scale(scale);
      canvas.translate(-glyphBounds.left, -glyphBounds.top);
    } else {
      canvas.scale(size.width / viewport, size.height / viewport);
    }
    final line = Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = stroke
      ..strokeCap = StrokeCap.round
      ..isAntiAlias = true;
    final path = strokePath();
    final drawn = (progress / 0.7).clamp(0.0, 1.0);
    if (drawn >= 1) {
      canvas.drawPath(path, line);
    } else if (drawn > 0) {
      final metrics = path.computeMetrics().toList();
      final total = metrics.fold<double>(0, (sum, m) => sum + m.length);
      var remaining = total * drawn;
      for (final PathMetric metric in metrics) {
        if (remaining <= 0) break;
        final length = remaining < metric.length ? remaining : metric.length;
        canvas.drawPath(metric.extractPath(0, length), line);
        remaining -= metric.length;
      }
    }
    final landing = ((progress - 0.7) / 0.3).clamp(0.0, 1.0);
    if (landing > 0) {
      final fill = Paint()
        ..color = color
        ..isAntiAlias = true;
      // The dot travels the last stretch forward from the shoulder's end.
      final center = Offset.lerp(const Offset(54, 38), dotCenter, landing)!;
      canvas.drawCircle(center, dotRadius * landing, fill);
    }
    canvas.restore();
  }

  @override
  bool shouldRepaint(RelayMarkPainter oldDelegate) {
    return oldDelegate.color != color ||
        oldDelegate.progress != progress ||
        oldDelegate.tight != tight;
  }
}
