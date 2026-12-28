import 'package:material_ui/material_ui.dart';

import '../../../../core/ui/components/relay_hero.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import 'taste_journey.dart';

/// The block that says where a person is in Memes, with an icon and [body].
class TasteHero extends StatelessWidget {
  const TasteHero({
    super.key,
    required this.icon,
    required this.title,
    required this.body,
    this.person = false,
    this.spoken = false,
  });

  final IconData icon;
  final String title;
  final String body;

  /// Whether it is about somebody: such a block has the colour for people.
  final bool person;

  /// Whether a screen reader says the title by itself.
  final bool spoken;

  @override
  Widget build(BuildContext context) {
    final semantic = RelaySemanticColors.of(context);
    final colors = person ? semantic.areaYou : semantic.areaMemes;
    final text = Theme.of(context).textTheme;
    // Large words need the whole width, or they break in the middle, and leave
    // no room for the button below unless they are a step smaller.
    final large = TasteJourney.stacks(context);
    return RelayHero(
      colors: colors,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Expanded(
                child: Semantics(
                  header: true,
                  liveRegion: spoken,
                  child: Text(
                    title,
                    style: (large ? text.titleLarge : text.headlineSmall)
                        ?.copyWith(color: colors.on),
                  ),
                ),
              ),
              if (!large) ...[
                const SizedBox(width: RelaySpacing.sm),
                ExcludeSemantics(child: Icon(icon, color: colors.on)),
              ],
            ],
          ),
          const SizedBox(height: RelaySpacing.sm),
          Text(
            body,
            style: (large ? text.bodyMedium : text.bodyLarge)?.copyWith(
              color: colors.on,
            ),
          ),
        ],
      ),
    );
  }
}
