import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../tokens/relay_size.dart';
import '../tokens/relay_semantic_colors.dart';

/// The six spot illustrations of `design/10` §10.
enum RelayIllustrationKind {
  handoff,
  memeCards,
  emptyChats,
  inbox,
  noResult,
  offline,
  success,
}

/// A decorative spot illustration drawn with a [CustomPainter] in theme
/// colors only (`primary`, `primaryContainer`, `onSurfaceVariant`), 6 dp
/// round-capped strokes at 160 dp. Excluded from semantics: the text next to
/// it carries the meaning.
class RelayIllustration extends StatelessWidget {
  const RelayIllustration({
    super.key,
    required this.kind,
    this.size = RelaySize.illustration,
  });

  final RelayIllustrationKind kind;
  final double size;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return ExcludeSemantics(
      child: CustomPaint(
        size: Size.square(size),
        painter: RelayIllustrationPainter(
          kind: kind,
          primary: scheme.primary,
          primaryContainer: scheme.primaryContainer,
          neutral: scheme.onSurfaceVariant,
          art: RelaySemanticColors.of(context).art,
        ),
      ),
    );
  }
}

/// Paints one [RelayIllustrationKind] on a 160-unit canvas scaled to size.
class RelayIllustrationPainter extends CustomPainter {
  const RelayIllustrationPainter({
    required this.kind,
    required this.primary,
    required this.primaryContainer,
    required this.neutral,
    this.art,
  });

  final RelayIllustrationKind kind;
  final Color primary;
  final Color primaryContainer;
  final Color neutral;
  final RelayArtColors? art;

  static const double canvasUnits = 160;
  static const double strokeWidth = 6;

  Paint _stroke(Color color) => Paint()
    ..color = color
    ..style = PaintingStyle.stroke
    ..strokeWidth = strokeWidth
    ..strokeCap = StrokeCap.round
    ..strokeJoin = StrokeJoin.round
    ..isAntiAlias = true;

  Paint _fill(Color color) => Paint()
    ..color = color
    ..isAntiAlias = true;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.save();
    canvas.scale(size.width / canvasUnits, size.height / canvasUnits);
    switch (kind) {
      case RelayIllustrationKind.handoff:
        _handoff(canvas);
      case RelayIllustrationKind.memeCards:
        _memeCards(canvas);
      case RelayIllustrationKind.emptyChats:
        _emptyChats(canvas);
      case RelayIllustrationKind.inbox:
        _inbox(canvas);
      case RelayIllustrationKind.noResult:
        _noResult(canvas);
      case RelayIllustrationKind.offline:
        _offline(canvas);
      case RelayIllustrationKind.success:
        _success(canvas);
    }
    canvas.restore();
  }

  /// Two bubbles pass a baton between them.
  void _handoff(Canvas canvas) {
    final ink = art?.ink ?? neutral;
    final left = art?.fill1 ?? primary;
    final right = art?.fill3 ?? primaryContainer;
    final baton = art?.fill2 ?? primary;
    final leftBubble = Path()
      ..moveTo(75, 76)
      ..cubicTo(75, 56, 61, 44, 42, 44)
      ..cubicTo(23, 44, 9, 56, 9, 73)
      ..cubicTo(9, 84, 14, 92, 22, 97)
      ..quadraticBezierTo(22, 104, 16, 109)
      ..quadraticBezierTo(28, 108, 33, 102)
      ..cubicTo(56, 106, 75, 96, 75, 76)
      ..close();
    final rightBubble = Path()
      ..moveTo(85, 76)
      ..cubicTo(85, 56, 99, 44, 118, 44)
      ..cubicTo(137, 44, 151, 56, 151, 73)
      ..cubicTo(151, 84, 146, 92, 138, 97)
      ..quadraticBezierTo(138, 104, 144, 109)
      ..quadraticBezierTo(132, 108, 127, 102)
      ..cubicTo(104, 106, 85, 96, 85, 76)
      ..close();
    for (final (path, color) in [(leftBubble, left), (rightBubble, right)]) {
      canvas.drawPath(path, _fill(color));
      canvas.drawPath(path, _stroke(ink)..strokeWidth = 2);
    }
    canvas.save();
    canvas.translate(80, 75);
    canvas.rotate(0.48);
    final bar = RRect.fromRectAndRadius(
      const Rect.fromLTWH(-7, -30, 14, 60),
      const Radius.circular(5),
    );
    canvas.drawRRect(bar, _fill(baton));
    canvas.drawRRect(bar, _stroke(ink)..strokeWidth = 2);
    canvas.drawLine(
      const Offset(-6, -15),
      const Offset(6, -15),
      _stroke(ink)..strokeWidth = 2,
    );
    canvas.drawLine(
      const Offset(-6, 15),
      const Offset(6, 15),
      _stroke(ink)..strokeWidth = 2,
    );
    canvas.restore();
  }

  void _memeCards(Canvas canvas) {
    void card(double x, double angle, Color color) {
      canvas.save();
      canvas.translate(x, 80);
      canvas.rotate(angle);
      final rect = RRect.fromRectAndRadius(
        const Rect.fromLTWH(-32, -48, 64, 96),
        const Radius.circular(12),
      );
      canvas.drawRRect(rect, _fill(color));
      canvas.drawRRect(rect, _stroke(art?.ink ?? neutral)..strokeWidth = 2);
      canvas.drawCircle(const Offset(0, -10), 9, _fill(art?.paper ?? neutral));
      final hills = Path()
        ..moveTo(-22, 30)
        ..lineTo(-7, 10)
        ..lineTo(3, 20)
        ..lineTo(12, 8)
        ..lineTo(23, 30)
        ..close();
      canvas.drawPath(hills, _fill(art?.ink ?? neutral));
      canvas.restore();
    }

    card(48, -0.22, art?.fill1 ?? primary);
    card(112, 0.22, art?.fill3 ?? primaryContainer);
    card(80, 0, art?.fill2 ?? primary);
  }

  /// Two speech bubbles, one ember-filled, with the dot between them.
  void _emptyChats(Canvas canvas) {
    final outline = Path()
      ..addRRect(RRect.fromLTRBR(16, 24, 92, 80, const Radius.circular(20)))
      ..moveTo(32, 80)
      ..lineTo(28, 96)
      ..lineTo(48, 80);
    canvas.drawPath(outline, _stroke(neutral));
    final filled = Path()
      ..addRRect(RRect.fromLTRBR(68, 84, 144, 136, const Radius.circular(20)))
      ..moveTo(116, 136)
      ..lineTo(132, 150)
      ..lineTo(132, 130)
      ..close();
    canvas.drawPath(filled, _fill(primary));
    canvas.drawCircle(const Offset(120, 52), 10, _fill(primary));
  }

  /// An envelope with the dot rising out of it.
  void _inbox(Canvas canvas) {
    canvas.drawRRect(
      RRect.fromLTRBR(24, 68, 136, 136, const Radius.circular(12)),
      _fill(primaryContainer),
    );
    canvas.drawRRect(
      RRect.fromLTRBR(24, 68, 136, 136, const Radius.circular(12)),
      _stroke(neutral),
    );
    final flap = Path()
      ..moveTo(28, 74)
      ..lineTo(80, 108)
      ..lineTo(132, 74);
    canvas.drawPath(flap, _stroke(neutral));
    canvas.drawLine(
      const Offset(80, 50),
      const Offset(80, 58),
      _stroke(primary),
    );
    canvas.drawCircle(const Offset(80, 30), 12, _fill(primary));
  }

  /// A magnifier ring with a small question mark.
  void _noResult(Canvas canvas) {
    canvas.drawCircle(const Offset(70, 70), 40, _fill(primaryContainer));
    canvas.drawCircle(const Offset(70, 70), 40, _stroke(neutral));
    canvas.drawLine(
      const Offset(100, 100),
      const Offset(134, 134),
      _stroke(neutral)..strokeWidth = strokeWidth * 2,
    );
    final question = Path()
      ..moveTo(58, 60)
      ..cubicTo(58, 46, 82, 46, 82, 60)
      ..cubicTo(82, 70, 70, 70, 70, 80);
    canvas.drawPath(question, _stroke(primary));
    canvas.drawCircle(const Offset(70, 94), 4, _fill(primary));
  }

  /// A broken arc with the dot resting beneath it.
  void _offline(Canvas canvas) {
    const center = Offset(80, 104);
    final rect = Rect.fromCircle(center: center, radius: 60);
    canvas.drawArc(
      rect,
      math.pi * 1.05,
      math.pi * 0.35,
      false,
      _stroke(neutral),
    );
    canvas.drawArc(
      rect,
      math.pi * 1.6,
      math.pi * 0.35,
      false,
      _stroke(neutral),
    );
    canvas.drawLine(
      const Offset(44, 136),
      const Offset(116, 136),
      _stroke(primaryContainer),
    );
    canvas.drawCircle(const Offset(80, 122), 10, _fill(primary));
  }

  /// The dot landing in a ring, with three short spark lines.
  void _success(Canvas canvas) {
    const center = Offset(80, 96);
    canvas.drawCircle(center, 40, _fill(primaryContainer));
    canvas.drawCircle(center, 40, _stroke(primary));
    canvas.drawCircle(center, 14, _fill(primary));
    final spark = _stroke(primary);
    canvas.drawLine(const Offset(80, 22), const Offset(80, 38), spark);
    canvas.drawLine(const Offset(38, 38), const Offset(48, 50), spark);
    canvas.drawLine(const Offset(122, 38), const Offset(112, 50), spark);
  }

  @override
  bool shouldRepaint(RelayIllustrationPainter oldDelegate) {
    return oldDelegate.kind != kind ||
        oldDelegate.primary != primary ||
        oldDelegate.primaryContainer != primaryContainer ||
        oldDelegate.neutral != neutral ||
        oldDelegate.art != art;
  }
}
