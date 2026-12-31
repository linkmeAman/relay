import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/fireside_providers.dart';
import '../../domain/fireside_models.dart';
import 'fireside_parts.dart';

/// Bottom sheet opened from `+ -> Fireside question` in a chat.
class FiresideSheet extends ConsumerStatefulWidget {
  const FiresideSheet({
    super.key,
    required this.conversationId,
    required this.peerName,
    this.canAnswer = true,
  });

  final String conversationId;
  final String? peerName;
  final bool canAnswer;

  @override
  ConsumerState<FiresideSheet> createState() => _FiresideSheetState();
}

class _FiresideSheetState extends ConsumerState<FiresideSheet> {
  late final AppLifecycleListener _lifecycle;
  bool _cannotShare = false;
  String? _error;
  String? _errorDay;
  bool _sawUnanswered = false;
  bool _spoken = false;

  @override
  void initState() {
    super.initState();
    // Day may pass while the phone slept.
    _lifecycle = AppLifecycleListener(
      onResume: () => ref.invalidate(firesideTodayProvider),
    );
  }

  @override
  void didUpdateWidget(FiresideSheet oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.conversationId != widget.conversationId ||
        oldWidget.canAnswer != widget.canAnswer) {
      _cannotShare = false;
      _error = null;
      _sawUnanswered = false;
      _spoken = false;
    }
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    super.dispose();
  }

  Future<void> _pick(String day, FiresidePick choice) async {
    final l10n = AppLocalizations.of(context);
    final conversationId = widget.conversationId;
    setState(() => _error = null);
    try {
      final result = await ref
          .read(firesideActionsProvider.notifier)
          .answer(conversationId: conversationId, day: day, choice: choice);
      if (!mounted ||
          widget.conversationId != conversationId ||
          ref.read(firesideTodayProvider) != day ||
          result == null) {
        return;
      }
      switch (result) {
        case FiresideAnswerResult.sent:
          if (ModalRoute.of(context)?.isCurrent ?? false) {
            _speakOnChat(l10n, day, choice);
            Navigator.of(context).pop();
          }
        case FiresideAnswerResult.cannotShare:
          setState(() => _cannotShare = true);
        case FiresideAnswerResult.alreadyAnswered:
          break;
      }
    } on Object catch (error) {
      if (!mounted ||
          widget.conversationId != conversationId ||
          ref.read(firesideTodayProvider) != day) {
        return;
      }
      final key = (conversationId: conversationId, day: day);
      if (ref.read(firesideAnswersProvider(key)).value?.mine != null) return;
      setState(() {
        _error = firesideFailureMessage(l10n, error);
        _errorDay = day;
      });
    }
  }

  /// Leaves the result to a snackbar on the chat, because this sheet closes
  /// now and maybe no card shows it there. Only for a screen reader. Android
  /// has no announcements (`MediaQuery.supportsAnnounce` is false there), and a
  /// snackbar is a live region.
  void _speakOnChat(AppLocalizations l10n, String day, FiresidePick mine) {
    if (!MediaQuery.accessibleNavigationOf(context)) return;
    final question = ref.read(firesideQuestionProvider(day));
    if (question == null) return;
    final key = (conversationId: widget.conversationId, day: day);
    final theirs = ref.read(firesideAnswersProvider(key)).value?.theirs;
    // "You chose …" alone claims nothing: the comparison is still to come.
    if (theirs != null &&
        !ref.read(firesideSpokenProvider(key).notifier).claim()) {
      return;
    }
    final peer = widget.peerName ?? l10n.firesideThem;
    RelaySnackbar.show(
      context,
      message: theirs == mine
          ? l10n.firesideBothChose(question.word(mine))
          : [
              l10n.firesideMine(question.word(mine)),
              if (theirs != null)
                '$peer: ${firesideCapitalize(question.word(theirs))}',
            ].join(' '),
    );
  }

  void _updateSpoken(
    FiresideKey key,
    AsyncValue<FiresideAnswers> answersAsync, {
    required bool allowButtons,
    required bool inSight,
  }) {
    final answers = answersAsync.value;
    // After a failed refresh the last known answers still stand here.
    if (answers == null) {
      _sawUnanswered = false;
      _spoken = false;
    } else if (answers.mine == null) {
      _spoken = false;
      if (allowButtons) _sawUnanswered = true;
    } else if (!inSight) {
      // [_sawUnanswered] stays, so that the result is spoken on return.
      _spoken = false;
    } else if (_sawUnanswered) {
      _spoken =
          answers.theirs == null ||
          ref.read(firesideSpokenProvider(key).notifier).claim();
      _sawUnanswered = false;
    } else if (_spoken && answers.theirs != null) {
      // "You chose …" has turned into the comparison, which is read out too.
      ref.read(firesideSpokenProvider(key).notifier).claim();
    }
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final day = ref.watch(firesideTodayProvider);
    final question = ref.watch(firesideQuestionProvider(day));
    final key = (conversationId: widget.conversationId, day: day);
    final answersAsync = ref.watch(firesideAnswersProvider(key));
    final sending = ref.watch(
      firesideActionsProvider.select((inFlight) => inFlight[key]),
    );
    final allowButtons = widget.canAnswer && !_cannotShare;
    final peerLabel = widget.peerName ?? l10n.firesideThem;

    if (question == null) {
      return RelayBanner(
        kind: RelayBannerKind.error,
        message: relayFailureText(
          l10n,
          const RelayFailure(RelayErrorCode.invalidInput),
        ),
      );
    }

    final inSight =
        TickerMode.valuesOf(context).enabled &&
        (ModalRoute.isCurrentOf(context) ?? true);
    ref.watch(firesideSpokenProvider(key));
    _updateSpoken(
      key,
      answersAsync,
      allowButtons: allowButtons,
      // Sending closes the sheet: see [_speakOnChat].
      inSight: inSight && sending == null,
    );

    final answers = answersAsync.value;
    if (_errorDay != day || answers?.mine != null) _error = null;
    final Widget body;
    if (answers == null && answersAsync.isLoading) {
      body = RelayLoadingView(label: l10n.firesideLoading, compact: true);
    } else if (answers == null &&
        !answersAsync.isLoading &&
        answersAsync.hasError) {
      final error = answersAsync.error!;
      final retryable = relayFailureRetryable(error);
      body = RelayBanner(
        kind: RelayBannerKind.error,
        message: firesideFailureMessage(l10n, error),
        actionLabel: retryable ? l10n.actionRetry : null,
        onAction: retryable ? () => retryFiresideAnswers(ref, key) : null,
      );
    } else {
      final mine = answers?.mine;
      final theirs = answers?.theirs;
      if (mine != null) {
        body = Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            FiresideLiveResult(
              spoken: _spoken,
              child: theirs == null
                  ? Text(
                      l10n.firesideMine(question.word(mine)),
                      style: theme.textTheme.bodyLarge,
                    )
                  : FiresideComparison(
                      question: question,
                      mine: mine,
                      theirs: theirs,
                      peerName: peerLabel,
                      textColor: theme.colorScheme.onSurface,
                    ),
            ),
            const SizedBox(height: RelaySpacing.md),
            Text(
              l10n.firesideTomorrow,
              style: theme.textTheme.bodyMedium?.copyWith(
                color: theme.colorScheme.onSurfaceVariant,
              ),
            ),
          ],
        );
      } else if (!allowButtons) {
        body = Text(
          l10n.firesideCannotAnswer,
          style: theme.textTheme.bodyLarge,
        );
      } else {
        body = Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            if (theirs != null) ...[
              Text(
                switch (widget.peerName) {
                  final name? => l10n.firesideTheirs(name),
                  null => l10n.firesideTheirsUnnamed,
                },
                style: theme.textTheme.bodyMedium?.copyWith(
                  color: theme.colorScheme.onSurfaceVariant,
                ),
              ),
              const SizedBox(height: RelaySpacing.md),
            ],
            FiresideChoiceButtons(
              question: question,
              sending: sending,
              onCard: false,
              onPick: (choice) => unawaited(_pick(day, choice)),
            ),
          ],
        );
      }
    }

    return PopScope(
      canPop: sending == null,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          Text(
            l10n.firesideQuestion(
              firesideCapitalize(question.first),
              question.second,
            ),
            style: theme.textTheme.titleLarge,
          ),
          const SizedBox(height: RelaySpacing.lg),
          if (_error case final error?) ...[
            RelayBanner(kind: RelayBannerKind.error, message: error),
            const SizedBox(height: RelaySpacing.md),
          ],
          body,
        ],
      ),
    );
  }
}
