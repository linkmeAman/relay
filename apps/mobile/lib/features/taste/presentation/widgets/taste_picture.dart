import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_icon_button.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/taste_pictures.dart';
import '../../domain/taste_models.dart';
import 'equal_buttons.dart';

/// The picture with this hash, whole, in the room it gets. Its description is
/// up to the parent. With [compact] a failure is only a button.
class _Picture extends ConsumerWidget {
  const _Picture(this.hash, {this.compact = false});

  final String hash;
  final bool compact;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    void retry() => ref.invalidate(tastePictureProvider(hash));
    return ref
        .watch(tastePictureProvider(hash))
        .when(
          skipLoadingOnRefresh: false,
          loading: () => const ExcludeSemantics(
            child: Center(
              child: SizedBox.square(
                dimension: RelaySize.icon,
                child: CircularProgressIndicator(strokeWidth: 2),
              ),
            ),
          ),
          error: (_, _) => Center(
            child: compact
                ? RelayIconButton(
                    icon: Icons.refresh_rounded,
                    tooltip: l10n.tastePictureRetry,
                    onPressed: retry,
                  )
                : SingleChildScrollView(
                    padding: const EdgeInsets.all(RelaySpacing.md),
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Text(
                          l10n.tastePictureError,
                          textAlign: TextAlign.center,
                        ),
                        RelayButton(
                          label: l10n.actionTryAgain,
                          variant: RelayButtonVariant.text,
                          onPressed: retry,
                        ),
                      ],
                    ),
                  ),
          ),
          data: (bytes) => ExcludeSemantics(
            child: LayoutBuilder(
              builder: (context, constraints) => Image.memory(
                bytes,
                fit: BoxFit.contain,
                width: constraints.maxWidth,
                height: constraints.maxHeight,
                cacheWidth:
                    (constraints.maxWidth *
                            MediaQuery.devicePixelRatioOf(context))
                        .ceil(),
                gaplessPlayback: true,
                filterQuality: FilterQuality.medium,
              ),
            ),
          ),
        );
  }
}

/// One card of the deck: nothing but its picture.
class CardFace extends StatelessWidget {
  const CardFace(this.card, {super.key});

  final TasteCard card;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return RepaintBoundary(
      child: Material(
        color: scheme.surfaceContainerLow,
        clipBehavior: Clip.antiAlias,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(RelayRadius.lg),
          side: BorderSide(color: scheme.outlineVariant),
        ),
        child: Padding(
          padding: const EdgeInsets.all(RelaySpacing.xs),
          child: _Picture(card.picture),
        ),
      ),
    );
  }
}

/// A card in a list: the picture and what it shows, side by side or, with
/// large text, below each other.
class CardRow extends StatelessWidget {
  const CardRow(this.card, {super.key});

  final TasteCard card;

  @override
  Widget build(BuildContext context) {
    final picture = ClipRRect(
      borderRadius: BorderRadius.circular(RelayRadius.sm),
      child: SizedBox(
        width: RelaySize.illustrationCompact,
        height: RelaySize.chatRow,
        child: _Picture(card.picture, compact: true),
      ),
    );
    final words = Text(
      card.description,
      semanticsLabel: AppLocalizations.of(context)
          .tasteReadPicture(card.description),
      style: Theme.of(context).textTheme.bodyMedium,
    );
    return Padding(
      padding: const EdgeInsets.all(RelaySpacing.md),
      child: isLargeText(context)
          ? Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                picture,
                const SizedBox(height: RelaySpacing.sm),
                words,
              ],
            )
          : Row(
              children: [
                picture,
                const SizedBox(width: RelaySpacing.md),
                Expanded(child: words),
              ],
            ),
    );
  }
}
