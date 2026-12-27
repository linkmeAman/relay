import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_avatar.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_hero.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/feedback/copy_username.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';

/// Who is signed in, on the colours of the You area (`design/15` §1), with the
/// one thing to do here: copy the username to give it to somebody.
class AccountHero extends StatelessWidget {
  const AccountHero({super.key, required this.handle, required this.email});

  final String handle;
  final String email;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final colors = RelaySemanticColors.of(context).areaYou;
    // A username has no place to break: large text starts from a smaller size.
    final largeText = MediaQuery.textScalerOf(context).scale(1) > 1.5;
    final name = largeText
        ? theme.textTheme.titleLarge
        : theme.textTheme.headlineMedium;
    return RelayHero(
      colors: colors,
      child: Column(
        children: [
          // An avatar can have the colour of the area: the ring sets it apart.
          DecoratedBox(
            decoration: BoxDecoration(
              color: scheme.surfaceContainerLow,
              shape: BoxShape.circle,
            ),
            child: Padding(
              padding: const EdgeInsets.all(RelaySpacing.xs),
              child: RelayAvatar(handle: handle, size: RelayAvatarSize.hero),
            ),
          ),
          const SizedBox(height: RelaySpacing.md),
          Text(
            '@$handle',
            style: name?.copyWith(color: colors.on),
            textAlign: TextAlign.center,
          ),
          const SizedBox(height: RelaySpacing.xs),
          Text(
            email,
            style: theme.textTheme.bodyMedium?.copyWith(color: colors.on),
            textAlign: TextAlign.center,
          ),
          const SizedBox(height: RelaySpacing.lg),
          RelayButton(
            label: AppLocalizations.of(context).actionCopyUsername,
            icon: Icons.content_copy_rounded,
            variant: RelayButtonVariant.outlined,
            onPressed: () => copyUsername(context, handle),
          ),
        ],
      ),
    );
  }
}

/// The place of the [AccountHero] while the account loads: a neutral card with
/// a placeholder circle and the compact loading label.
class AccountHeroLoading extends StatelessWidget {
  const AccountHeroLoading({super.key, required this.label});

  final String label;

  @override
  Widget build(BuildContext context) {
    return RelaySection(
      children: [
        Padding(
          padding: const EdgeInsets.all(RelaySpacing.xl),
          child: Column(
            children: [
              SizedBox.square(
                dimension: RelayAvatarSize.hero,
                child: DecoratedBox(
                  decoration: BoxDecoration(
                    color: Theme.of(context)
                        .colorScheme
                        .surfaceContainerHighest,
                    shape: BoxShape.circle,
                  ),
                ),
              ),
              const SizedBox(height: RelaySpacing.md),
              RelayLoadingView(label: label, compact: true),
            ],
          ),
        ),
      ],
    );
  }
}
