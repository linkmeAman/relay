import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/introduction_controller.dart';
import 'text_room.dart';

/// The place in the deck, at the end of the app bar.
class DeckPosition extends StatelessWidget {
  const DeckPosition(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsetsDirectional.only(end: RelaySpacing.lg),
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: theme.colorScheme.surfaceContainerHigh,
          borderRadius: BorderRadius.circular(RelayRadius.pill),
        ),
        child: Padding(
          padding: const EdgeInsets.symmetric(
            horizontal: RelaySpacing.md,
            vertical: RelaySpacing.xs,
          ),
          child: Text(text, style: theme.textTheme.labelMedium),
        ),
      ),
    );
  }
}

/// Shown in place of the cards once after reaching the needed number of
/// answers: explains only what is known, guards against accidental dismissal
/// for [wait] and until the answering finger is up, and offers to return to
/// Memes or keep sorting.
class DeckAfterTwenty extends StatefulWidget {
  const DeckAfterTwenty({
    super.key,
    required this.introductions,
    required this.introduction,
    required this.unsaved,
    required this.spoken,
    required this.fingerDown,
    required this.onRetry,
    required this.onBack,
    required this.onSettings,
    required this.onSortMore,
    required this.onOpenIntroduction,
    required this.onOpenChat,
  });

  /// Minimum time after appearing before the buttons react.
  static const Duration wait = Duration(milliseconds: 700);

  final bool introductions;
  final IntroductionView introduction;
  final bool unsaved;
  final bool spoken;
  final ValueListenable<bool> fingerDown;
  final VoidCallback onRetry;
  final VoidCallback onBack;
  final VoidCallback onSettings;
  final VoidCallback onSortMore;
  final VoidCallback onOpenIntroduction;
  final ValueChanged<String> onOpenChat;

  @override
  State<DeckAfterTwenty> createState() => _DeckAfterTwentyState();
}

class _DeckAfterTwentyState extends State<DeckAfterTwenty> {
  Timer? _timer;
  bool _timeUp = false;

  bool get _ready => _timeUp && !widget.fingerDown.value;

  @override
  void initState() {
    super.initState();
    widget.fingerDown.addListener(_onPointer);
    _timer = Timer(DeckAfterTwenty.wait, () {
      if (mounted) setState(() => _timeUp = true);
    });
  }

  @override
  void didUpdateWidget(DeckAfterTwenty oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.fingerDown != widget.fingerDown) {
      oldWidget.fingerDown.removeListener(_onPointer);
      widget.fingerDown.addListener(_onPointer);
    }
  }

  @override
  void dispose() {
    _timer?.cancel();
    widget.fingerDown.removeListener(_onPointer);
    super.dispose();
  }

  void _onPointer() {
    if (mounted) setState(() {});
  }

  Widget _bodyText(BuildContext context, String text) {
    final theme = Theme.of(context);
    return Text(
      text,
      textAlign: TextAlign.center,
      style: theme.textTheme.bodyLarge?.copyWith(
        color: theme.colorScheme.onSurfaceVariant,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final colors = RelaySemanticColors.of(context);
    final (heading, body, primaryLabel, primaryAction) = switch ((
      widget.unsaved,
      widget.introduction,
    )) {
      (true, _) => (
        l10n.tasteAfter20DoneTitle,
        RelayBanner(
          message: l10n.tasteUnsaved,
          kind: RelayBannerKind.warning,
          actionLabel: l10n.tasteSendAgain,
          onAction: widget.onRetry,
        ),
        widget.introductions ? l10n.tasteBackToMemes : l10n.tasteNextSettings,
        widget.introductions ? widget.onBack : widget.onSettings,
      ),
      (false, IntroductionMatched(:final nickname, :final conversationId)) => (
        l10n.tasteBothYes(nickname),
        _bodyText(context, l10n.tasteBothYesBody),
        l10n.tasteOpenChat,
        () => widget.onOpenChat(conversationId),
      ),
      (false, _) when !widget.introductions => (
        l10n.tasteAfter20DoneTitle,
        _bodyText(context, l10n.tasteAfter20OffBody),
        l10n.tasteNextSettings,
        widget.onSettings,
      ),
      (false, IntroductionOpen(:final introduction))
          when introduction.reply == null =>
        (
          l10n.tasteFoundTitle,
          _bodyText(context, l10n.tasteProgressFull),
          l10n.tasteMeet(introduction.nickname),
          widget.onOpenIntroduction,
        ),
      (false, IntroductionNone() || IntroductionReported()) => (
        l10n.tasteAfter20Title,
        const _WhatHappensNext(),
        l10n.tasteBackToMemes,
        widget.onBack,
      ),
      (
        false,
        IntroductionLoading() || IntroductionFailed() || IntroductionOpen(),
      ) =>
        (
          l10n.tasteAfter20DoneTitle,
          _bodyText(context, l10n.tasteProgressFull),
          l10n.tasteBackToMemes,
          widget.onBack,
        ),
    };
    return LayoutBuilder(
      builder: (context, constraints) => SingleChildScrollView(
        child: ConstrainedBox(
          constraints: BoxConstraints(minHeight: constraints.maxHeight),
          child: Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(
                maxWidth: RelayLayout.formWidth,
              ),
              child: Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: RelaySpacing.lg,
                  vertical: RelaySpacing.md,
                ),
                child: Column(
                  mainAxisAlignment: MainAxisAlignment.spaceBetween,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    const SizedBox.shrink(),
                    Padding(
                      padding: const EdgeInsets.only(bottom: RelaySpacing.lg),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          Center(
                            child: ExcludeSemantics(
                              child: Container(
                                width: RelaySize.touch,
                                height: RelaySize.touch,
                                alignment: Alignment.center,
                                decoration: BoxDecoration(
                                  shape: BoxShape.circle,
                                  color: colors.stepDone.fill,
                                ),
                                child: Icon(
                                  Icons.check_rounded,
                                  size: RelaySize.icon,
                                  color: colors.stepDone.on,
                                ),
                              ),
                            ),
                          ),
                          const SizedBox(height: RelaySpacing.md),
                          Semantics(
                            container: true,
                            liveRegion: widget.spoken && !widget.unsaved,
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.stretch,
                              children: [
                                Semantics(
                                  header: true,
                                  child: Text(
                                    heading,
                                    textAlign: TextAlign.center,
                                    style: theme.textTheme.headlineMedium,
                                  ),
                                ),
                                const SizedBox(height: RelaySpacing.lg),
                                if (!widget.unsaved) body,
                              ],
                            ),
                          ),
                          if (widget.unsaved) body,
                        ],
                      ),
                    ),
                    AbsorbPointer(
                      absorbing: !_ready,
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        spacing: RelaySpacing.sm,
                        children: [
                          RelayButton(
                            label: primaryLabel,
                            size: RelayButtonSize.large,
                            expand: true,
                            onPressed: () {
                              if (_ready) primaryAction();
                            },
                          ),
                          RelayButton(
                            label: l10n.tasteSortMore,
                            size: RelayButtonSize.regular,
                            variant: RelayButtonVariant.outlined,
                            expand: true,
                            onPressed: () {
                              if (_ready) widget.onSortMore();
                            },
                          ),
                        ],
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _WhatHappensNext extends StatelessWidget {
  const _WhatHappensNext();

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final colors = RelaySemanticColors.of(context);
    final steps = [
      (
        Icons.search_rounded,
        colors.stepNow.fill,
        colors.stepNow.on,
        l10n.tasteAfter20StepOne,
      ),
      (
        Icons.waving_hand_rounded,
        scheme.secondaryContainer,
        scheme.onSecondaryContainer,
        l10n.tasteAfter20StepTwo,
      ),
      (
        Icons.chat_bubble_outline_rounded,
        colors.iconTile.fill,
        colors.iconTile.on,
        l10n.tasteAfter20StepThree,
      ),
    ];
    Widget line() => SizedBox(
      width: RelaySize.settingsIconTile,
      child: Center(
        child: VerticalDivider(
          width: 2,
          thickness: 2,
          color: scheme.outlineVariant,
        ),
      ),
    );
    return Material(
      color: scheme.surfaceContainerLow,
      clipBehavior: Clip.antiAlias,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(RelayRadius.lg),
        side: BorderSide(color: colors.cardBorder),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(
          horizontal: RelaySpacing.lg,
          vertical: RelaySpacing.md,
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Semantics(
              header: true,
              child: Text(
                l10n.tasteAfter20NextTitle,
                style: theme.textTheme.titleMedium,
              ),
            ),
            const SizedBox(height: RelaySpacing.md),
            for (var i = 0; i < steps.length; i++) ...[
              if (i > 0)
                Align(
                  alignment: AlignmentDirectional.centerStart,
                  child: SizedBox(height: RelaySpacing.md, child: line()),
                ),
              Stack(
                children: [
                  Positioned.fill(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        SizedBox(
                          width: RelaySize.settingsIconTile,
                          height: RelaySize.settingsIconTile / 2,
                          child: i > 0 ? line() : null,
                        ),
                        Expanded(
                          child: i < steps.length - 1
                              ? line()
                              : const SizedBox.shrink(),
                        ),
                      ],
                    ),
                  ),
                  Row(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      ExcludeSemantics(
                        child: Container(
                          width: RelaySize.settingsIconTile,
                          height: RelaySize.settingsIconTile,
                          alignment: Alignment.center,
                          decoration: BoxDecoration(
                            shape: BoxShape.circle,
                            color: steps[i].$2,
                          ),
                          child: Icon(
                            steps[i].$1,
                            size: RelaySize.iconDense,
                            color: steps[i].$3,
                          ),
                        ),
                      ),
                      const SizedBox(width: RelaySpacing.md),
                      Expanded(
                        child: Text(
                          steps[i].$4,
                          style: theme.textTheme.bodyMedium,
                        ),
                      ),
                    ],
                  ),
                ],
              ),
            ],
          ],
        ),
      ),
    );
  }
}

/// In place of the cards after the last one. It never scrolls by itself: the
/// page gives it [heightAt] at least.
class DeckEnd extends StatelessWidget {
  const DeckEnd(this.note, {super.key});

  final String? note;

  static TextStyle? _title(BuildContext context) =>
      Theme.of(context).textTheme.titleLarge;
  static TextStyle? _body(BuildContext context) =>
      Theme.of(context).textTheme.bodyLarge;

  /// The height that its words take at [width].
  double heightAt(BuildContext context, double width) {
    final last = AppLocalizations.of(context).tasteLastCard;
    return textHeight(context, last, _title(context), width) +
        switch (note) {
          final note? =>
            RelaySpacing.xs + textHeight(context, note, _body(context), width),
          null => 0,
        };
  }

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, room) => Column(
      mainAxisAlignment: MainAxisAlignment.center,
      children: [
        if (room.maxHeight >=
            RelaySize.illustration + heightAt(context, room.maxWidth))
          const RelayIllustration(kind: RelayIllustrationKind.success),
        Text(
          AppLocalizations.of(context).tasteLastCard,
          textAlign: TextAlign.center,
          style: _title(context),
        ),
        if (note case final note?) ...[
          const SizedBox(height: RelaySpacing.xs),
          Text(
            note,
            textAlign: TextAlign.center,
            style: _body(
              context,
            )?.copyWith(color: Theme.of(context).colorScheme.onSurfaceVariant),
          ),
        ],
      ],
    ),
  );
}

/// The ways on after the last card, in place of the answers.
class DeckWaysOn extends StatelessWidget {
  const DeckWaysOn({
    super.key,
    required this.onShowSkipped,
    required this.onFinish,
  });

  /// Null when no card was skipped.
  final VoidCallback? onShowSkipped;
  final VoidCallback onFinish;

  /// The height it takes at [width], with a little to spare.
  double heightAt(BuildContext context, double width) {
    final l10n = AppLocalizations.of(context);
    double button(String label) => math.max(
      RelaySize.buttonLarge,
      RelaySpacing.lg +
          textHeight(
            context,
            label,
            Theme.of(context).textTheme.titleMedium,
            width - RelaySpacing.xl * 2,
          ),
    );
    return button(l10n.tasteSeeYours) +
        (onShowSkipped == null
            ? 0
            : button(l10n.tasteShowSkipped) + RelaySpacing.sm);
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return Column(
      spacing: RelaySpacing.sm,
      children: [
        if (onShowSkipped != null)
          RelayButton(
            label: l10n.tasteShowSkipped,
            size: RelayButtonSize.large,
            expand: true,
            onPressed: onShowSkipped,
          ),
        RelayButton(
          label: l10n.tasteSeeYours,
          size: RelayButtonSize.large,
          variant: onShowSkipped != null
              ? RelayButtonVariant.tonal
              : RelayButtonVariant.primary,
          expand: true,
          onPressed: onFinish,
        ),
      ],
    );
  }
}
