import 'package:material_ui/material_ui.dart';

import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';

/// The drawn campfire over a solved puzzle. Only a picture: the words below it
/// say everything.
class CampfirePicture extends StatelessWidget {
  const CampfirePicture({super.key});

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final colors = RelaySemanticColors.of(context);
    final compact =
        MediaQuery.sizeOf(context).height <= RelayLayout.navDockHeight ||
        MediaQuery.textScalerOf(context).scale(1) > 1.5;
    return ExcludeSemantics(
      child: Container(
        padding: const EdgeInsets.symmetric(vertical: RelaySpacing.lg),
        alignment: Alignment.center,
        decoration: BoxDecoration(
          color: scheme.primaryContainer,
          borderRadius: BorderRadius.circular(RelayRadius.lg),
        ),
        child: CustomPaint(
          size: Size.square(
            compact ? RelaySize.illustrationCompact : RelaySize.illustration,
          ),
          painter: _Fire(
            flame: scheme.primary,
            glow: colors.stepNow.fill,
            heart: colors.art.paper,
            wood: colors.art.ink,
          ),
        ),
      ),
    );
  }
}

class _Fire extends CustomPainter {
  const _Fire({
    required this.flame,
    required this.glow,
    required this.heart,
    required this.wood,
  });

  final Color flame;
  final Color glow;
  final Color heart;
  final Color wood;

  /// Drawn on a field of 100 by 100.
  @override
  void paint(Canvas canvas, Size size) {
    canvas
      ..save()
      ..scale(size.width / 100, size.height / 100);
    final log = Paint()
      ..color = wood
      ..strokeCap = StrokeCap.round
      ..strokeWidth = 12;
    canvas
      ..drawLine(const Offset(12, 90), const Offset(88, 76), log)
      ..drawLine(const Offset(12, 76), const Offset(88, 90), log);
    void drop(Color color, double top, double width, double bottom) {
      final height = bottom - top;
      canvas.drawPath(
        Path()
          ..moveTo(50, top)
          ..cubicTo(
            50 + width * 0.35,
            top + height * 0.25,
            50 + width / 2,
            top + height * 0.45,
            50 + width / 2,
            bottom - width / 2,
          )
          ..arcToPoint(
            Offset(50 - width / 2, bottom - width / 2),
            radius: Radius.circular(width / 2),
          )
          ..cubicTo(
            50 - width / 2,
            top + height * 0.45,
            50 - width * 0.35,
            top + height * 0.25,
            50,
            top,
          )
          ..close(),
        Paint()..color = color,
      );
    }

    drop(flame, 6, 50, 86);
    drop(glow, 28, 32, 82);
    drop(heart, 48, 16, 78);
    for (final (x, y, radius, color) in [
      (18.0, 28.0, 3.0, flame),
      (30.0, 12.0, 2.0, glow),
      (72.0, 8.0, 2.0, flame),
      (82.0, 24.0, 3.0, glow),
    ]) {
      canvas.drawCircle(Offset(x, y), radius, Paint()..color = color);
    }
    canvas.restore();
  }

  @override
  bool shouldRepaint(_Fire old) =>
      flame != old.flame ||
      glow != old.glow ||
      heart != old.heart ||
      wood != old.wood;
}
