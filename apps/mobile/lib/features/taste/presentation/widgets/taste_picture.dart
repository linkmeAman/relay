import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_icon_button.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/taste_pictures.dart';
import '../../domain/taste_models.dart';
import 'text_room.dart';

/// The picture with this hash, whole, in the room it gets. Its description is
/// up to the parent. With [compact] a failure is only a button, below
/// [description] where there is room for it.
class _Picture extends ConsumerWidget {
  const _Picture(this.hash, {this.compact = false, this.description});

  final String hash;
  final bool compact;
  final String? description;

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
                ? Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      if (description case final description?)
                        Flexible(child: _Description(description)),
                      RelayIconButton(
                        icon: Icons.refresh_rounded,
                        tooltip: l10n.tastePictureRetry,
                        onPressed: retry,
                      ),
                    ],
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

/// What a small picture shows, on as many whole lines as there is room for.
class _Description extends StatelessWidget {
  const _Description(this.text);

  final String text;

  @override
  Widget build(BuildContext context) {
    final style = Theme.of(context).textTheme.bodySmall;
    return LayoutBuilder(
      builder: (context, constraints) {
        final line = textHeight(context, text, style, double.infinity);
        final lines = constraints.maxHeight ~/ line;
        if (lines == 0) return const SizedBox.shrink();
        return ExcludeSemantics(
          child: Text(
            text,
            maxLines: lines,
            overflow: TextOverflow.ellipsis,
            textAlign: TextAlign.center,
            style: style,
          ),
        );
      },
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
          // Inside the round corners, so that they cut nothing off.
          padding: const EdgeInsets.all(RelaySpacing.md),
          child: _Picture(card.picture),
        ),
      ),
    );
  }
}

/// Shows a small picture as large as the phone allows, with its description.
Future<void> _enlarge(BuildContext context, TasteCard card) => showDialog(
  context: context,
  builder: (context) => Dialog(
    insetPadding: const EdgeInsets.all(RelaySpacing.lg),
    child: Padding(
      padding: const EdgeInsets.all(RelaySpacing.md),
      child: Column(
        children: [
          Expanded(
            child: InteractiveViewer(
              child: _Picture(card.picture, compact: true),
            ),
          ),
          const SizedBox(height: RelaySpacing.sm),
          // A long description scrolls and leaves the picture its room.
          ConstrainedBox(
            constraints: BoxConstraints(
              maxHeight: MediaQuery.sizeOf(context).height / 5,
            ),
            child: SingleChildScrollView(
              child: Text(card.description, textAlign: TextAlign.center),
            ),
          ),
          RelayButton(
            label: MaterialLocalizations.of(context).closeButtonLabel,
            variant: RelayButtonVariant.text,
            onPressed: () => Navigator.of(context).pop(),
          ),
        ],
      ),
    ),
  ),
);

/// A card among others: a square with its picture. What it shows is read out,
/// and a tap shows it larger, since memes hold small text.
class CardTile extends StatelessWidget {
  const CardTile(this.card, {super.key});

  final TasteCard card;

  @override
  Widget build(BuildContext context) => AspectRatio(
    aspectRatio: 1,
    child: Material(
      color: Theme.of(context).colorScheme.surfaceContainerLow,
      clipBehavior: Clip.antiAlias,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(RelayRadius.md),
        side: BorderSide(color: RelaySemanticColors.of(context).cardBorder),
      ),
      child: Semantics(
        container: true,
        button: true,
        label: AppLocalizations.of(context).tasteReadPicture(card.description),
        onTapHint: AppLocalizations.of(context).tasteEnlarge,
        child: InkWell(
          onTap: () => _enlarge(context, card),
          child: Padding(
            padding: const EdgeInsets.all(RelaySpacing.sm),
            child: _Picture(
              card.picture,
              compact: true,
              description: card.description,
            ),
          ),
        ),
      ),
    ),
  );
}
