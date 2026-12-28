import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_avatar.dart';
import '../../../../core/ui/components/relay_hero.dart';
import '../../../../core/ui/formatting/relay_timestamp_label.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../domain/taste_models.dart';
import 'equal_buttons.dart';
import 'taste_journey.dart';

/// Who the introduction is about, by nickname only, and until when it is open.
class PersonHero extends StatelessWidget {
  const PersonHero(this.introduction, {super.key});

  final TasteIntroduction introduction;

  @override
  Widget build(BuildContext context) {
    final colors = RelaySemanticColors.of(context).areaYou;
    return RelayHero(
      colors: colors,
      child: PersonName(
        introduction.nickname,
        color: colors.on,
        // Large words have it in the page: the shared memes come first.
        below: TasteJourney.stacks(context)
            ? null
            : OpenUntil(introduction, color: colors.on),
      ),
    );
  }
}

/// The nickname with its initials, on a block of the colour for people.
class PersonName extends StatelessWidget {
  const PersonName(this.nickname, {super.key, required this.color, this.below});

  final String nickname;
  final Color color;
  final Widget? below;

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    // A name in another script has no Latin initials: then a plain figure.
    final initials = RelayAvatar.initialsOf(nickname) != '?';
    // An avatar may have the colour of the block, so it stands on its own.
    final avatar = ExcludeSemantics(
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: Theme.of(context).colorScheme.surface,
          shape: BoxShape.circle,
        ),
        child: Padding(
          padding: const EdgeInsets.all(RelaySpacing.xs),
          child: RelayAvatar(
            handle: initials ? nickname : null,
            size: RelayAvatarSize.xl,
          ),
        ),
      ),
    );
    final large = isLargeText(context);
    final name = Semantics(
      header: true,
      child: Text(
        nickname,
        style: (large ? text.headlineSmall : text.headlineMedium)?.copyWith(
          color: color,
        ),
      ),
    );
    final words = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        name,
        if (below case final below?) ...[
          const SizedBox(height: RelaySpacing.xs),
          below,
        ],
      ],
    );
    // A large name needs the whole width.
    if (large) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Align(alignment: AlignmentDirectional.centerStart, child: avatar),
          const SizedBox(height: RelaySpacing.sm),
          words,
        ],
      );
    }
    return Row(
      children: [
        avatar,
        const SizedBox(width: RelaySpacing.lg),
        Expanded(child: words),
      ],
    );
  }
}

/// How long the introduction can be answered.
class OpenUntil extends StatelessWidget {
  const OpenUntil(this.introduction, {super.key, required this.color});

  final TasteIntroduction introduction;
  final Color color;

  @override
  Widget build(BuildContext context) {
    final closesAt = introduction.closesAt;
    final locale = Localizations.localeOf(context);
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Icon(Icons.schedule_rounded, size: RelaySize.iconDense, color: color),
        const SizedBox(width: RelaySpacing.sm),
        Expanded(
          child: Text(
            AppLocalizations.of(context).tasteClosesAt(
              relayFullDateLabel(closesAt, locale: locale),
              relayClockLabel(
                closesAt,
                locale: locale,
                use24HourFormat: MediaQuery.alwaysUse24HourFormatOf(context),
              ),
            ),
            style: Theme.of(context).textTheme.titleSmall
                ?.copyWith(color: color),
          ),
        ),
      ],
    );
  }
}
