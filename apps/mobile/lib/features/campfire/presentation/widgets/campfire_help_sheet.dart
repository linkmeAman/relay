import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_sheet.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../domain/campfire_game.dart';
import 'camp_ground.dart';
import 'camp_square.dart';
import 'campfire_night_strip.dart';
import 'night_marks.dart';

/// "How to play", with a small solved board and the four nights.
abstract final class CampfireHelpSheet {
  static Future<void> show(BuildContext context) => RelaySheet.show<void>(
    context,
    title: AppLocalizations.of(context).campfireHelp,
    child: const _Help(),
  );
}

class _Help extends StatelessWidget {
  const _Help();

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final media = MediaQuery.of(context);
    final maxScroll = media.size.height - media.viewPadding.vertical - 220;
    final stackText = media.textScaler.scale(1) > RelayLayout.stackTextScale;

    final body = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const Center(child: CampfireExample()),
        const SizedBox(height: RelaySpacing.lg),
        for (final text in [
          l10n.campfireHelpGoal,
          l10n.campfireHelpTouch,
          l10n.campfireHelpTap,
          l10n.campfireHelpHint,
        ]) ...[
          Text(text, style: theme.textTheme.bodyLarge),
          const SizedBox(height: RelaySpacing.md),
        ],
        const SizedBox(height: RelaySpacing.sm),
        Semantics(
          header: true,
          child: Text(
            l10n.campfireNightHelpTitle,
            style: theme.textTheme.titleLarge,
          ),
        ),
        const SizedBox(height: RelaySpacing.md),
        _NightRow(
          night: const ClearNight(),
          title: l10n.campfireNightClearTitle,
          sentence: l10n.campfireNightHelpClear,
          stacked: stackText,
        ),
        const SizedBox(height: RelaySpacing.sm),
        _NightRow(
          night: RainNight(const [4]),
          title: l10n.campfireNightRainTitle,
          sentence: l10n.campfireNightRainBody,
          stacked: stackText,
        ),
        const SizedBox(height: RelaySpacing.sm),
        _NightRow(
          night: const WindNight(falling: true),
          title: l10n.campfireNightWindTitle,
          sentence: l10n.campfireNightHelpWind,
          stacked: stackText,
        ),
        const SizedBox(height: RelaySpacing.sm),
        _NightRow(
          night: SmokeNight(const [4]),
          title: l10n.campfireNightSmokeTitle,
          sentence: l10n.campfireNightHelpSmoke,
          stacked: stackText,
        ),
      ],
    );

    final done = RelayButton(
      label: l10n.campfireHelpDone,
      onPressed: () => Navigator.of(context).pop(),
    );

    if (stackText || maxScroll < 200) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          body,
          const SizedBox(height: RelaySpacing.lg),
          done,
        ],
      );
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        ConstrainedBox(
          constraints: BoxConstraints(maxHeight: maxScroll),
          child: SingleChildScrollView(child: body),
        ),
        const SizedBox(height: RelaySpacing.md),
        done,
      ],
    );
  }
}

class _NightRow extends StatelessWidget {
  const _NightRow({
    required this.night,
    required this.title,
    required this.sentence,
    required this.stacked,
  });

  final CampfireNight night;
  final String title;
  final String sentence;
  final bool stacked;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final palette = campfireNightColors(context, night);
    final drawing = ExcludeSemantics(child: _NightExample(night));
    final words = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          title,
          style: theme.textTheme.titleMedium?.copyWith(color: palette.onFill),
        ),
        const SizedBox(height: RelaySpacing.xs),
        Text(
          sentence,
          style: theme.textTheme.bodyMedium?.copyWith(color: palette.onFill),
        ),
      ],
    );
    return MergeSemantics(
      child: Container(
        padding: const EdgeInsets.all(RelaySpacing.md),
        decoration: BoxDecoration(
          color: palette.fill,
          borderRadius: BorderRadius.circular(RelayRadius.md),
        ),
        child: stacked
            ? Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  drawing,
                  const SizedBox(height: RelaySpacing.sm),
                  words,
                ],
              )
            : Row(
                children: [
                  drawing,
                  const SizedBox(width: RelaySpacing.md),
                  Expanded(child: words),
                ],
              ),
      ),
    );
  }
}

class _NightExample extends StatelessWidget {
  const _NightExample(this.night);

  final CampfireNight night;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final colors = RelaySemanticColors.of(context);
    return Container(
      width: RelaySize.field,
      height: RelaySize.field,
      padding: const EdgeInsets.all(RelaySpacing.xs),
      decoration: BoxDecoration(
        color: scheme.surfaceContainerLowest,
        borderRadius: BorderRadius.circular(RelayRadius.sm),
      ),
      child: CustomPaint(
        painter: _NightExamplePainter(
          night: night,
          ink: colors.campInk,
          flame: scheme.primary,
          wind: colors.success,
        ),
      ),
    );
  }
}

class _NightExamplePainter extends CustomPainter {
  const _NightExamplePainter({
    required this.night,
    required this.ink,
    required this.flame,
    required this.wind,
  });

  final CampfireNight night;
  final Color ink;
  final Color flame;
  final Color wind;

  @override
  void paint(Canvas canvas, Size size) {
    const count = 3;
    const gap = 2.0;
    final cell = (size.width - gap * (count - 1)) / count;
    final border = Paint()
      ..color = ink
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1;
    Rect cellRect(int index) => Rect.fromLTWH(
      (index % count) * (cell + gap),
      (index ~/ count) * (cell + gap),
      cell,
      cell,
    );
    for (var i = 0; i < count * count; i++) {
      canvas.drawRRect(
        RRect.fromRectAndRadius(cellRect(i), const Radius.circular(3)),
        border,
      );
    }
    switch (night) {
      case ClearNight():
        drawMiniFlame(canvas, cellRect(4), flame);
      case RainNight():
        drawWetCell(canvas, cellRect(4), ink);
      case WindNight():
        drawMiniFlame(canvas, cellRect(2), flame);
        drawWindArrow(canvas, Offset.zero & size, wind);
      case SmokeNight():
        drawSmokeCell(canvas, cellRect(4), ink);
        drawMiniFlame(canvas, cellRect(0), flame);
    }
  }

  @override
  bool shouldRepaint(_NightExamplePainter old) =>
      night != old.night ||
      ink != old.ink ||
      flame != old.flame ||
      wind != old.wind;
}

/// A solved board of four by four.
class CampfireExample extends StatelessWidget {
  const CampfireExample({super.key});

  static const int size = 4;
  static const List<int> areas = [
    0, 0, 0, 1, //
    2, 0, 1, 1, //
    2, 2, 3, 1, //
    2, 3, 3, 3, //
  ];
  static const Set<int> fires = {1, 7, 8, 14};

  static const double _side = RelaySize.illustration / size;

  @override
  Widget build(BuildContext context) => Semantics(
    image: true,
    label: AppLocalizations.of(context).campfireHelpExample,
    excludeSemantics: true,
    child: SizedBox.square(
      dimension: RelaySize.illustration,
      child: Directionality(
        textDirection: TextDirection.ltr,
        child: CampGround(
          size: size,
          areas: areas,
          child: Column(
            children: [
              for (var row = 0; row < size; row++)
                Row(
                  children: [
                    for (var column = 0; column < size; column++)
                      CampSquare(
                        side: _side,
                        cell: fires.contains(row * size + column)
                            ? FireCell.fire
                            : FireCell.empty,
                      ),
                  ],
                ),
            ],
          ),
        ),
      ),
    ),
  );
}
