import 'package:material_ui/material_ui.dart';

import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../domain/campfire_game.dart';
import 'night_marks.dart';

/// The ground of a board: a colour and a thick edge for every camp, thin lines
/// between its squares, and any wet or smoking signs under marks and fires.
/// The edge alone tells a camp (UID-013).
class CampGround extends StatelessWidget {
  const CampGround({
    super.key,
    required this.size,
    required this.areas,
    this.night = const ClearNight(),
    required this.child,
  });

  final int size;
  final List<int> areas;
  final CampfireNight night;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final colors = RelaySemanticColors.of(context);
    return CustomPaint(
      painter: _Camps(size, areas, colors.campPalette, colors.campInk, night),
      foregroundPainter: _Edges(size, areas, colors.campInk),
      child: child,
    );
  }
}

RRect _outline(Size size) => RRect.fromRectAndRadius(
  (Offset.zero & size).deflate(RelaySize.campEdge / 2),
  const Radius.circular(RelayRadius.md),
);

class _Camps extends CustomPainter {
  const _Camps(this.count, this.areas, this.fills, this.ink, this.night);

  final int count;
  final List<int> areas;
  final List<Color> fills;
  final Color ink;
  final CampfireNight night;

  @override
  void paint(Canvas canvas, Size size) {
    final side = size.width / count;
    canvas
      ..save()
      ..clipRRect(_outline(size));
    for (var cell = 0; cell < areas.length; cell++) {
      canvas.drawRect(
        // A hair larger, so that no gap shows between two squares.
        Rect.fromLTWH(
          cell % count * side,
          cell ~/ count * side,
          side + 0.5,
          side + 0.5,
        ),
        Paint()..color = fills[areas[cell] % fills.length],
      );
    }
    switch (night) {
      case RainNight(:final cells):
        for (final cell in cells) {
          if (cell >= 0 && cell < count * count) {
            drawWetCell(
              canvas,
              Rect.fromLTWH(
                cell % count * side,
                cell ~/ count * side,
                side,
                side,
              ),
              ink,
            );
          }
        }
      case SmokeNight(:final cells):
        for (final cell in cells) {
          if (cell >= 0 && cell < count * count) {
            drawSmokeCell(
              canvas,
              Rect.fromLTWH(
                cell % count * side,
                cell ~/ count * side,
                side,
                side,
              ),
              ink,
            );
          }
        }
      case ClearNight() || WindNight():
        break;
    }
    final line = Paint()
      ..color = ink.withValues(alpha: 0.2)
      ..strokeWidth = RelaySize.campLine;
    for (var i = 1; i < count; i++) {
      canvas
        ..drawLine(Offset(i * side, 0), Offset(i * side, size.height), line)
        ..drawLine(Offset(0, i * side), Offset(size.width, i * side), line);
    }
    canvas.restore();
  }

  @override
  bool shouldRepaint(_Camps old) =>
      count != old.count ||
      areas != old.areas ||
      fills != old.fills ||
      ink != old.ink ||
      night != old.night;
}

class _Edges extends CustomPainter {
  const _Edges(this.count, this.areas, this.ink);

  final int count;
  final List<int> areas;
  final Color ink;

  @override
  void paint(Canvas canvas, Size size) {
    final side = size.width / count;
    final edge = Paint()
      ..color = ink
      ..style = PaintingStyle.stroke
      ..strokeCap = StrokeCap.round
      ..strokeWidth = RelaySize.campEdge;
    canvas
      ..drawRRect(_outline(size), edge)
      ..save()
      // An edge that ends at the frame does not stick out of it.
      ..clipRRect(_outline(size));
    for (var cell = 0; cell < areas.length; cell++) {
      final column = cell % count;
      final row = cell ~/ count;
      final end = Offset((column + 1) * side, (row + 1) * side);
      if (column + 1 < count && areas[cell] != areas[cell + 1]) {
        canvas.drawLine(Offset(end.dx, row * side), end, edge);
      }
      if (row + 1 < count && areas[cell] != areas[cell + count]) {
        canvas.drawLine(Offset(column * side, end.dy), end, edge);
      }
    }
    canvas.restore();
  }

  @override
  bool shouldRepaint(_Edges old) =>
      count != old.count || areas != old.areas || ink != old.ink;
}
