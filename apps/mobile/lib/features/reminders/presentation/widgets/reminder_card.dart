import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/reminder_actions.dart';
import '../../application/reminders_providers.dart';
import '../../domain/reminder_card_state.dart';
import '../../domain/reminder_models.dart';
import 'reminder_alerts_question.dart';
import 'reminder_now_on_resume.dart';
import 'reminder_words.dart';

/// A reminder in a chat, in place of its message text. The chat gives it its
/// width, its side and the time of the message.
///
/// Nobody is told whether the other person added it, so the card never says so.
class ReminderCard extends ConsumerWidget {
  const ReminderCard({
    super.key,
    required this.offer,
    required this.sentByMe,
    required this.peerHandle,
    this.peerDeleted = false,
  });

  final ReminderOffer offer;
  final bool sentByMe;

  /// The other person of the chat, without the `@`; null while not known.
  final String? peerHandle;

  /// The handle of a deleted account is a placeholder and never shown.
  final bool peerDeleted;

  Future<void> _run(
    BuildContext context,
    WidgetRef ref,
    Future<bool> Function(ReminderActions actions) change,
    String said, {
    bool adds = false,
  }) async {
    final l10n = AppLocalizations.of(context);
    final here = reminderPageCheck(context);
    String message;
    try {
      if (!await change(ref.read(reminderActionsProvider.notifier))) return;
      message = said;
      if (adds && context.mounted && here() && isFirstReminder(ref, offer.id)) {
        await askForReminderAlerts(context, here);
      }
    } on Object catch (error) {
      message = reminderErrorText(l10n, error);
    }
    if (context.mounted && (!adds || here())) {
      RelaySnackbar.show(context, message: message);
    }
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) =>
      ReminderNowOnResume(child: _card(context, ref));

  Widget _card(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final now = ref.watch(reminderNowProvider);
    final matchingId = ref.watch(
      remindersProvider.select(
        (list) => list.value?.where((each) => each.id == offer.id).firstOrNull,
      ),
    );
    final mismatch =
        matchingId != null &&
        (!matchingId.shared ||
            matchingId.conversationId != offer.conversationId ||
            matchingId.text != offer.text);
    final mine = mismatch ? null : matchingId;
    // A list that can't be read doesn't stand in the way: adding twice is
    // harmless.
    final known = ref.watch(
      remindersProvider.select((list) => list.hasValue || list.hasError),
    );
    final busy = ref.watch(
      reminderActionsProvider.select((ids) => ids.contains(offer.id)),
    );
    final refusals = refusedRemindersProvider(offer.conversationId);
    final refused = ref.watch(refusals.select((ids) => ids.contains(offer.id)));
    final state = mismatch
        ? ReminderCardState.unknown
        : reminderCardState(
            mine: mine,
            known: known,
            sentByMe: sentByMe,
            dueAt: offer.dueAt,
            now: now,
            refused: refused,
          );
    final handle = peerHandle;
    final person = handle == null || peerDeleted
        ? null
        : reminderPerson(context, handle);
    final title = mine?.text ?? offer.text;
    // The alert comes at the time on the person's own list.
    final when = reminderWhen(context, mine?.dueAt ?? offer.dueAt, now);
    return _Frame(
      icon: state == ReminderCardState.done
          ? Icons.check_rounded
          : Icons.notifications_none_rounded,
      from: sentByMe
          ? l10n.remindersCardYours
          : peerDeleted
          ? l10n.remindersCardFrom(l10n.deletedUser)
          : person == null
          ? l10n.remindersOptionsTitle
          : l10n.remindersCardFrom(person),
      title: title,
      when: when,
      status: switch (state) {
        ReminderCardState.unknown ||
        ReminderCardState.offered => l10n.remindersCardForBoth,
        ReminderCardState.refused => l10n.remindersCardRefused,
        ReminderCardState.mine when !sentByMe => l10n.remindersCardMine,
        ReminderCardState.mine || ReminderCardState.sent =>
          person == null
              ? l10n.remindersCardForBoth
              : l10n.remindersCardSent(person),
        ReminderCardState.done => l10n.remindersCardDone,
        ReminderCardState.passed => l10n.remindersCardPassed,
      },
      buttons: switch (state) {
        ReminderCardState.offered => [
          RelayButton(
            label: l10n.remindersCardAdd,
            expand: true,
            loading: busy,
            onPressed: () => unawaited(
              _run(
                context,
                ref,
                (actions) => actions.accept(offer),
                l10n.remindersSetFor(when),
                adds: true,
              ),
            ),
          ),
          RelayButton(
            label: l10n.remindersCardNoThanks,
            variant: RelayButtonVariant.text,
            expand: true,
            onPressed: busy
                ? null
                : () => ref.read(refusals.notifier).refuse(offer.id),
          ),
        ],
        ReminderCardState.mine => [
          RelayButton(
            label: l10n.remindersActionDone,
            expand: true,
            loading: busy,
            onPressed: () => unawaited(
              _run(
                context,
                ref,
                (actions) => actions.done(offer.id),
                l10n.remindersMarkedDone(title),
              ),
            ),
          ),
        ],
        _ => const [],
      },
    );
  }
}

/// The message that a shared reminder is done, in place of its text.
class ReminderDoneCard extends StatelessWidget {
  const ReminderDoneCard({super.key, required this.text});

  final String text;

  @override
  Widget build(BuildContext context) => _Frame(
    icon: Icons.check_rounded,
    title: AppLocalizations.of(context).remindersMarkedDone(text),
  );
}

class _Frame extends StatelessWidget {
  const _Frame({
    required this.icon,
    required this.title,
    this.from,
    this.when,
    this.status,
    this.buttons = const [],
  });

  final IconData icon;

  /// Only spoken: on the screen the side of the card says it.
  final String? from;
  final String title;
  final String? when;
  final String? status;
  final List<Widget> buttons;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final color = scheme.onSecondaryContainer;
    final status = this.status;
    final when = this.when;
    return Material(
      color: scheme.secondaryContainer,
      borderRadius: BorderRadius.circular(RelayRadius.lg),
      child: Padding(
        padding: const EdgeInsets.all(RelaySpacing.lg),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            MergeSemantics(
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Semantics(
                    label: from,
                    child: Container(
                      width: RelaySize.settingsIconTile,
                      height: RelaySize.settingsIconTile,
                      decoration: BoxDecoration(
                        color: scheme.surfaceContainerLow,
                        shape: BoxShape.circle,
                      ),
                      child: Icon(
                        icon,
                        size: RelaySize.iconDense,
                        color: scheme.secondary,
                      ),
                    ),
                  ),
                  const SizedBox(width: RelaySpacing.md),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Text(
                          title,
                          style: theme.textTheme.titleMedium?.copyWith(
                            color: color,
                          ),
                        ),
                        if (when != null) ...[
                          const SizedBox(height: RelaySpacing.xs),
                          Text(
                            when,
                            style: theme.textTheme.bodyMedium?.copyWith(
                              color: color,
                            ),
                          ),
                        ],
                        if (status != null) ...[
                          const SizedBox(height: RelaySpacing.xs),
                          Text(
                            status,
                            style: theme.textTheme.bodySmall?.copyWith(
                              color: color,
                            ),
                          ),
                        ],
                      ],
                    ),
                  ),
                ],
              ),
            ),
            if (buttons.isNotEmpty) ...[
              const SizedBox(height: RelaySpacing.md),
              // Text buttons stand on the card here, not on the page.
              TextButtonTheme(
                data: TextButtonThemeData(
                  style: TextButton.styleFrom(foregroundColor: color)
                      .merge(TextButtonTheme.of(context).style),
                ),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  mainAxisSize: MainAxisSize.min,
                  children: buttons,
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }
}
