import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:intl/intl.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/fireside_providers.dart';
import '../../domain/fireside_models.dart';
import 'fireside_parts.dart';

/// A daily fireside question card in a chat, in place of its message text.
///
/// Until the signed-in person has answered this day's question in this chat,
/// [choice] from a peer's card is never placed in the widget or semantics tree.
class FiresideCard extends ConsumerStatefulWidget {
  const FiresideCard({
    super.key,
    required this.conversationId,
    required this.day,
    required this.choice,
    required this.senderIsMe,
    required this.peerName,
    this.canAnswer = true,
  });

  final String conversationId;
  final String day;
  final FiresidePick choice;
  final bool senderIsMe;
  final String? peerName;
  final bool canAnswer;

  @override
  ConsumerState<FiresideCard> createState() => _FiresideCardState();
}

class _FiresideCardState extends ConsumerState<FiresideCard> {
  bool _cannotShare = false;
  bool _sawUnanswered = false;
  bool _spoken = false;

  @override
  void didUpdateWidget(FiresideCard oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.conversationId != widget.conversationId ||
        oldWidget.canAnswer != widget.canAnswer) {
      _cannotShare = false;
    }
    if (oldWidget.conversationId != widget.conversationId ||
        oldWidget.day != widget.day ||
        oldWidget.senderIsMe != widget.senderIsMe) {
      _sawUnanswered = false;
      _spoken = false;
    }
  }

  Future<void> _pick(FiresidePick choice) async {
    final l10n = AppLocalizations.of(context);
    final conversationId = widget.conversationId;
    final day = widget.day;
    try {
      final result = await ref
          .read(firesideActionsProvider.notifier)
          .answer(conversationId: conversationId, day: day, choice: choice);
      if (!mounted ||
          widget.conversationId != conversationId ||
          widget.day != day) {
        return;
      }
      if (result == FiresideAnswerResult.cannotShare) {
        setState(() => _cannotShare = true);
        RelaySnackbar.show(context, message: l10n.firesideCannotAnswer);
      }
    } on Object catch (error) {
      if (!mounted ||
          widget.conversationId != conversationId ||
          widget.day != day) {
        return;
      }
      RelaySnackbar.show(context, message: firesideFailureMessage(l10n, error));
    }
  }

  void _updateSpoken(
    FiresideKey key,
    AsyncValue<FiresideAnswers> answersAsync, {
    required bool allowButtons,
    required bool inSight,
  }) {
    if (widget.senderIsMe) {
      _sawUnanswered = false;
      _spoken = false;
      return;
    }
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
      _spoken = ref.read(firesideSpokenProvider(key).notifier).claim();
      _sawUnanswered = false;
    }
  }

  String _title(BuildContext context, AppLocalizations l10n, String today) {
    if (widget.day == today) return l10n.firesideTitle;
    final parsed = firesideParseDay(widget.day);
    if (parsed == null) return l10n.firesideTitle;
    final formatted = DateFormat.MMMMd(
      Localizations.localeOf(context).toLanguageTag(),
    ).format(parsed);
    return l10n.firesideCardTitle(formatted);
  }

  String _theirsPrompt(AppLocalizations l10n) => switch (widget.peerName) {
    final name? => l10n.firesideTheirs(name),
    null => l10n.firesideTheirsUnnamed,
  };

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final on = scheme.onTertiaryContainer;
    final bodyStyle = theme.textTheme.bodyMedium?.copyWith(color: on);
    final today = ref.watch(firesideTodayProvider);
    final question = ref.watch(firesideQuestionProvider(widget.day));
    final key = (conversationId: widget.conversationId, day: widget.day);
    final answersAsync = widget.senderIsMe
        ? null
        : ref.watch(firesideAnswersProvider(key));
    final answers = answersAsync?.value;
    final sending = ref.watch(
      firesideActionsProvider.select((inFlight) => inFlight[key]),
    );
    final peerLabel = widget.peerName ?? l10n.firesideThem;
    final allowButtons = widget.canAnswer && !_cannotShare;
    final inSight =
        TickerMode.valuesOf(context).enabled &&
        (ModalRoute.isCurrentOf(context) ?? true);
    if (answersAsync != null) {
      ref.watch(firesideSpokenProvider(key));
      _updateSpoken(
        key,
        answersAsync,
        allowButtons: allowButtons,
        inSight: inSight,
      );
    }

    return Container(
      padding: const EdgeInsets.all(RelaySpacing.lg),
      decoration: BoxDecoration(
        color: scheme.tertiaryContainer,
        borderRadius: BorderRadius.circular(RelayRadius.bubble),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          MergeSemantics(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.center,
              children: [
                const FiresideIcon(),
                const SizedBox(width: RelaySpacing.md),
                Expanded(
                  child: Text(
                    _title(context, l10n, today),
                    style: theme.textTheme.labelLarge?.copyWith(color: on),
                  ),
                ),
              ],
            ),
          ),
          if (question != null) ...[
            const SizedBox(height: RelaySpacing.md),
            Text(
              l10n.firesideQuestion(
                firesideCapitalize(question.first),
                question.second,
              ),
              style: theme.textTheme.titleLarge?.copyWith(color: on),
            ),
            const SizedBox(height: RelaySpacing.md),
            if (widget.senderIsMe)
              Text(
                l10n.firesideMine(question.word(widget.choice)),
                style: bodyStyle,
              )
            else if (answers == null &&
                !answersAsync!.isLoading &&
                answersAsync.hasError)
              _buildError(l10n: l10n, error: answersAsync.error!, key: key)
            else
              ..._buildTheirs(
                l10n: l10n,
                question: question,
                answers: answers,
                peerLabel: peerLabel,
                allowButtons: allowButtons,
                sending: sending,
                on: on,
                bodyStyle: bodyStyle,
              ),
          ],
        ],
      ),
    );
  }

  Widget _buildError({
    required AppLocalizations l10n,
    required Object error,
    required FiresideKey key,
  }) {
    final retryable = relayFailureRetryable(error);
    return RelayBanner(
      kind: RelayBannerKind.error,
      message: firesideFailureMessage(l10n, error),
      actionLabel: retryable ? l10n.actionRetry : null,
      onAction: retryable ? () => retryFiresideAnswers(ref, key) : null,
    );
  }

  List<Widget> _buildTheirs({
    required AppLocalizations l10n,
    required FiresideQuestion question,
    required FiresideAnswers? answers,
    required String peerLabel,
    required bool allowButtons,
    required FiresidePick? sending,
    required Color on,
    required TextStyle? bodyStyle,
  }) {
    final mine = answers?.mine;
    if (mine != null) {
      return [
        FiresideLiveResult(
          spoken: _spoken,
          child: FiresideComparison(
            question: question,
            mine: mine,
            // Safe: I have already answered, so comparing both choices is allowed.
            theirs: answers?.theirs ?? widget.choice,
            peerName: peerLabel,
            textColor: on,
          ),
        ),
      ];
    }
    if (!allowButtons && answers != null) {
      return [Text(l10n.firesideCannotAnswer, style: bodyStyle)];
    }
    return [
      Text(_theirsPrompt(l10n), style: bodyStyle),
      if (answers != null) ...[
        const SizedBox(height: RelaySpacing.md),
        FiresideChoiceButtons(
          question: question,
          sending: sending,
          onPick: (choice) => unawaited(_pick(choice)),
        ),
      ],
    ];
  }
}
