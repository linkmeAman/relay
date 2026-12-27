import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../tokens/relay_semantic_colors.dart';

/// The outlined or filled Memes destination icon.
class RelayMemeIcon extends StatelessWidget {
  const RelayMemeIcon({super.key, this.filled = false});

  final bool filled;

  @override
  Widget build(BuildContext context) {
    final theme = IconTheme.of(context);
    return CustomPaint(
      size: Size.square(theme.size ?? 24),
      painter: _MemePainter(
        theme.color ?? Theme.of(context).colorScheme.onSurface,
        RelaySemanticColors.of(context).areaMemes.fill,
        filled,
      ),
    );
  }
}

class _MemePainter extends CustomPainter {
  const _MemePainter(this.color, this.background, this.filled);
  final Color color;
  final Color background;
  final bool filled;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.scale(size.width / 24, size.height / 24);
    final stroke = Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = 2
      ..strokeCap = StrokeCap.round
      ..strokeJoin = StrokeJoin.round;
    canvas.drawPath(
      Path()
        ..moveTo(4.1, 8.2)
        ..lineTo(3, 14.8)
        ..quadraticBezierTo(2.7, 16.8, 4.6, 17.1)
        ..lineTo(5.6, 17.3),
      stroke,
    );
    canvas.translate(14, 12);
    canvas.rotate(8 * math.pi / 180);
    canvas.translate(-14, -12);
    final card = RRect.fromRectAndRadius(
      const Rect.fromLTWH(7.5, 3.5, 13, 17),
      const Radius.circular(3),
    );
    if (filled) canvas.drawRRect(card, Paint()..color = color);
    canvas.drawRRect(card, stroke);
    final face = filled ? background : color;
    canvas.drawCircle(const Offset(11.6, 9.6), 1.25, Paint()..color = face);
    canvas.drawCircle(const Offset(16.4, 9.6), 1.25, Paint()..color = face);
    canvas.drawPath(
      Path()
        ..moveTo(11, 13.4)
        ..quadraticBezierTo(14, 16.8, 17, 13.4),
      Paint()
        ..color = face
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1.8
        ..strokeCap = StrokeCap.round,
    );
  }

  @override
  bool shouldRepaint(_MemePainter oldDelegate) =>
      color != oldDelegate.color ||
      background != oldDelegate.background ||
      filled != oldDelegate.filled;
}
