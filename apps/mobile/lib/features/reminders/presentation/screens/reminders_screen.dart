import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_dialog.dart';
import '../../../../core/ui/components/relay_empty_view.dart';
import '../../../../core/ui/components/relay_error_view.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/motion/relay_motion.dart';
import '../../../../core/ui/navigation/push_once.dart';
import '../../application/reminder_actions.dart';
import '../../application/reminders_providers.dart';
import '../../domain/reminder_models.dart';
import '../../domain/reminder_sections.dart';
import '../widgets/new_reminder_sheet.dart';
import '../widgets/reminder_alerts_banner.dart';
import '../widgets/reminder_now_on_resume.dart';
import '../widgets/reminder_options_sheet.dart';
import '../widgets/reminder_sections_view.dart';
import '../widgets/reminder_time_sheet.dart';
import '../widgets/reminder_words.dart';

/// The person's reminders: what is due, what comes and what is done.
class RemindersScreen extends ConsumerStatefulWidget {
  const RemindersScreen({super.key, this.openId, this.topBanner});

  /// The reminder whose alert was tapped: it is marked and scrolled to.
  final String? openId;
  final Widget? topBanner;

  @override
  ConsumerState<RemindersScreen> createState() => _RemindersScreenState();
}

class _RemindersScreenState extends ConsumerState<RemindersScreen> {
  final GlobalKey _markedKey = GlobalKey();
  bool _doneOpen = false;

  /// Whether [RemindersScreen.openId] was looked for already: once, when the
  /// list is there. Later changes must not move the page again.
  bool _looked = false;

  @override
  void didUpdateWidget(RemindersScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.openId != widget.openId) _looked = false;
  }

  void _lookFor(String id, List<Reminder> reminders) {
    _looked = true;
    final found = reminders.where((each) => each.id == id).firstOrNull;
    if (found == null) return;
    if (found.isDone) _doneOpen = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final marked = _markedKey.currentContext;
      if (marked == null || !marked.mounted) return;
      unawaited(
        Scrollable.ensureVisible(
          marked,
          alignment: 0.1,
          duration: RelayMotion.of(marked, RelayMotion.medium),
        ),
      );
    });
  }

  /// Makes a change and says [said], or why it did not work.
  Future<void> _change(
    Future<bool> Function(ReminderActions actions) change,
    String said,
  ) async {
    final l10n = AppLocalizations.of(context);
    String message;
    try {
      if (!await change(ref.read(reminderActionsProvider.notifier))) return;
      message = said;
    } on Object catch (error) {
      message = reminderErrorText(l10n, error);
    }
    if (mounted) RelaySnackbar.show(context, message: message);
  }

  void _done(Reminder reminder) => unawaited(
    _change(
      (actions) => actions.done(reminder.id),
      AppLocalizations.of(context).remindersMarkedDone(reminder.text),
    ),
  );

  Future<void> _move(Reminder reminder, String title) async {
    final at = await ReminderTimeSheet.show(
      context,
      title: title,
      current: reminder.dueAt,
    );
    if (at == null || !mounted) return;
    await _change(
      (actions) => actions.move(reminder.id, at),
      AppLocalizations.of(context).remindersMoved(
        reminderWhen(context, at, ref.read(reminderClockProvider)()),
      ),
    );
  }

  Future<void> _delete(Reminder reminder) async {
    final l10n = AppLocalizations.of(context);
    final confirmed = await RelayDialog.confirm(
      context,
      title: l10n.remindersDeleteTitle,
      body: reminder.shared
          ? l10n.remindersDeleteSharedBody
          : l10n.remindersDeleteBody,
      confirmLabel: l10n.remindersActionDelete,
      cancelLabel: l10n.actionCancel,
      destructive: true,
    );
    if (!confirmed || !mounted) return;
    await _change(
      (actions) => actions.delete(reminder.id),
      l10n.remindersDeleted,
    );
  }

  Future<void> _options(Reminder reminder) async {
    final option = await ReminderOptionsSheet.show(context, reminder);
    if (option == null || !mounted) return;
    switch (option) {
      case ReminderOption.changeTime:
        await _move(
          reminder,
          AppLocalizations.of(context).remindersActionChangeTime,
        );
      case ReminderOption.openChat:
        unawaited(
          pushOnce(
            context,
            AppRoutes.conversationName,
            pathParameters: {
              AppRoutes.conversationIdParam: reminder.conversationId!,
            },
          ),
        );
      case ReminderOption.delete:
        await _delete(reminder);
    }
  }

  @override
  Widget build(BuildContext context) =>
      ReminderNowOnResume(child: _page(context));

  Widget _page(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final list = ref.watch(remindersProvider);
    final now = ref.watch(reminderNowProvider);
    final busy = ref.watch(reminderActionsProvider);
    final reminders = list.value;
    if (reminders == null) {
      final error = list.error;
      return RelayScaffold(
        title: l10n.remindersTitle,
        width: RelayContentWidth.list,
        topBanner: widget.topBanner,
        scroll: false,
        child: Center(
          child: error == null
              ? RelayLoadingView(label: l10n.remindersLoading)
              : SingleChildScrollView(
                  child: RelayErrorView(
                    message: reminderErrorText(l10n, error),
                    onRetry: relayFailureRetryable(error)
                        ? () => ref.invalidate(remindersProvider)
                        : null,
                  ),
                ),
        ),
      );
    }
    final openId = widget.openId;
    if (openId != null && !_looked) _lookFor(openId, reminders);
    final sections = ReminderSections.of(reminders, now);
    final theme = Theme.of(context);
    return RelayScaffold(
      title: l10n.remindersTitle,
      width: RelayContentWidth.list,
      topBanner: widget.topBanner,
      bottomBar: RelayButton(
        label: l10n.remindersNew,
        icon: Icons.add_rounded,
        size: RelayButtonSize.large,
        expand: true,
        onPressed: () => unawaited(NewReminderSheet.show(context)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          ReminderAlertsBanner(hasOpen: sections.hasOpen),
          if (sections.isEmpty)
            RelayEmptyView(
              illustration: RelayIllustrationKind.inbox,
              title: l10n.remindersEmptyTitle,
              message: l10n.remindersEmptyBody,
            )
          else
            ReminderSectionsView(
              sections: sections,
              now: now,
              busy: busy,
              doneOpen: _doneOpen,
              markedId: openId,
              markedKey: _markedKey,
              onDoneOpen: (open) => setState(() => _doneOpen = open),
              onOptions: (each) => unawaited(_options(each)),
              onDone: _done,
              onLater: (each) =>
                  unawaited(_move(each, l10n.remindersLaterTitle)),
            ),
          Text(
            l10n.remindersLateNote,
            textAlign: TextAlign.center,
            style: theme.textTheme.bodySmall?.copyWith(
              color: theme.colorScheme.onSurfaceVariant,
            ),
          ),
        ],
      ),
    );
  }
}
