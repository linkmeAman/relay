import 'package:material_ui/material_ui.dart';

/// Draws wet hatching inside [rect] and raindrops in its corners, so that a
/// cross or a fire in the middle stays clear.
void drawWetCell(Canvas canvas, Rect rect, Color ink) {
  canvas
    ..save()
    ..clipRect(rect);
  final step = rect.width / 4;
  final hatch = Paint()
    ..color = ink.withValues(alpha: 0.28)
    ..style = PaintingStyle.stroke
    ..strokeWidth = (rect.width * 0.028).clamp(0.8, 1.4);
  for (var x = -rect.height; x <= rect.width; x += step) {
    canvas.drawLine(
      Offset(rect.left + x, rect.bottom),
      Offset(rect.left + x + rect.height, rect.top),
      hatch,
    );
  }
  final dropPaint = Paint()..color = ink;
  final width = rect.width * 0.12;
  final height = rect.height * 0.20;
  for (final (fx, fy) in const [
    (0.17, 0.08),
    (0.83, 0.08),
    (0.17, 0.68),
    (0.83, 0.68),
  ]) {
    _drawDrop(
      canvas,
      Offset(rect.left + rect.width * fx, rect.top + rect.height * fy),
      width,
      height,
      dropPaint,
    );
  }
  canvas.restore();
}

/// Draws a curl of smoke inside [rect].
void drawSmokeCell(Canvas canvas, Rect rect, Color ink) {
  canvas
    ..save()
    ..clipRect(rect);
  final w = rect.width;
  final h = rect.height;
  Offset p(double fx, double fy) =>
      Offset(rect.left + w * fx, rect.top + h * fy);
  final stroke = Paint()
    ..color = ink
    ..style = PaintingStyle.stroke
    ..strokeCap = StrokeCap.round
    ..strokeJoin = StrokeJoin.round
    ..strokeWidth = (w * 0.055).clamp(1.2, 2.4);
  final cloud = Path()
    ..moveTo(p(0.28, 0.72).dx, p(0.28, 0.72).dy)
    ..cubicTo(
      p(0.14, 0.72).dx,
      p(0.14, 0.72).dy,
      p(0.12, 0.50).dx,
      p(0.12, 0.50).dy,
      p(0.24, 0.44).dx,
      p(0.24, 0.44).dy,
    )
    ..cubicTo(
      p(0.22, 0.26).dx,
      p(0.22, 0.26).dy,
      p(0.44, 0.20).dx,
      p(0.44, 0.20).dy,
      p(0.54, 0.30).dx,
      p(0.54, 0.30).dy,
    )
    ..cubicTo(
      p(0.68, 0.22).dx,
      p(0.68, 0.22).dy,
      p(0.86, 0.34).dx,
      p(0.86, 0.34).dy,
      p(0.82, 0.52).dx,
      p(0.82, 0.52).dy,
    )
    ..cubicTo(
      p(0.90, 0.62).dx,
      p(0.90, 0.62).dy,
      p(0.82, 0.74).dx,
      p(0.82, 0.74).dy,
      p(0.68, 0.72).dx,
      p(0.68, 0.72).dy,
    )
    ..close();
  final wisp = Path()
    ..moveTo(p(0.38, 0.20).dx, p(0.38, 0.20).dy)
    ..quadraticBezierTo(
      p(0.42, 0.12).dx,
      p(0.42, 0.12).dy,
      p(0.50, 0.12).dx,
      p(0.50, 0.12).dy,
    );
  canvas
    ..drawPath(cloud, stroke)
    ..drawPath(wisp, stroke)
    ..restore();
}

/// Draws a small flame centered in [rect] for the help examples.
void drawMiniFlame(Canvas canvas, Rect rect, Color color) {
  final width = rect.width * 0.48;
  final height = rect.height * 0.62;
  final top = Offset(rect.center.dx, rect.center.dy - height / 2);
  _drawDrop(canvas, top, width, height, Paint()..color = color);
}

/// Draws a diagonal top-left to bottom-right wind arrow across [rect].
void drawWindArrow(Canvas canvas, Rect rect, Color color) {
  final paint = Paint()
    ..color = color
    ..style = PaintingStyle.stroke
    ..strokeCap = StrokeCap.round
    ..strokeJoin = StrokeJoin.round
    ..strokeWidth = (rect.width * 0.036).clamp(1.2, 2.2);
  final inset = rect.width * 0.10;
  final start = Offset(rect.left + inset, rect.top + inset);
  final end = Offset(rect.right - inset, rect.bottom - inset);
  final head = rect.width * 0.14;
  canvas
    ..drawLine(start, end, paint)
    ..drawLine(end, Offset(end.dx - head, end.dy), paint)
    ..drawLine(end, Offset(end.dx, end.dy - head), paint);
}

void _drawDrop(
  Canvas canvas,
  Offset tip,
  double width,
  double height,
  Paint paint,
) {
  final bottom = tip.dy + height;
  final radius = width / 2;
  final path = Path()
    ..moveTo(tip.dx, tip.dy)
    ..cubicTo(
      tip.dx + width * 0.35,
      tip.dy + height * 0.25,
      tip.dx + radius,
      tip.dy + height * 0.45,
      tip.dx + radius,
      bottom - radius,
    )
    ..arcToPoint(
      Offset(tip.dx - radius, bottom - radius),
      radius: Radius.circular(radius),
    )
    ..cubicTo(
      tip.dx - radius,
      tip.dy + height * 0.45,
      tip.dx - width * 0.35,
      tip.dy + height * 0.25,
      tip.dx,
      tip.dy,
    )
    ..close();
  canvas.drawPath(path, paint);
}
