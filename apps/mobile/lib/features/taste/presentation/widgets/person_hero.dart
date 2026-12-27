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

/// Who the introduction is about, by nickname only, and until when it is open.
class PersonHero extends StatelessWidget {
  const PersonHero(this.introduction, {super.key});

  final TasteIntroduction introduction;

  @override
  Widget build(BuildContext context) {
    final colors = RelaySemanticColors.of(context).areaMemes;
    final text = Theme.of(context).textTheme;
    final locale = Localizations.localeOf(context);
    final TasteIntroduction(:nickname, :closesAt) = introduction;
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
          color: colors.on,
        ),
      ),
    );
    return RelayHero(
      colors: colors,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          // A large name needs the whole width.
          if (large) ...[
            Align(alignment: AlignmentDirectional.centerStart, child: avatar),
            const SizedBox(height: RelaySpacing.sm),
            name,
          ] else
            Row(
              children: [
                avatar,
                const SizedBox(width: RelaySpacing.lg),
                Expanded(child: name),
              ],
            ),
          const SizedBox(height: RelaySpacing.lg),
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              const Icon(Icons.schedule_rounded, size: RelaySize.iconDense),
              const SizedBox(width: RelaySpacing.sm),
              Expanded(
                child: Text(
                  AppLocalizations.of(context).tasteClosesAt(
                    relayFullDateLabel(closesAt, locale: locale),
                    relayClockLabel(
                      closesAt,
                      locale: locale,
                      use24HourFormat: MediaQuery.alwaysUse24HourFormatOf(
                        context,
                      ),
                    ),
                  ),
                  style: text.titleSmall?.copyWith(color: colors.on),
                ),
              ),
            ],
          ),
        ],
      ),
    );
  }
}
