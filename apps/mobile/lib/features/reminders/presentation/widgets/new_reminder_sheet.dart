import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_dialog.dart';
import '../../../../core/ui/components/relay_sheet.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/motion/relay_motion.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/reminder_actions.dart';
import '../../application/reminders_providers.dart';
import '../../domain/reminder_models.dart';
import '../../domain/reminder_text.dart';
import '../../domain/reminder_times.dart';
import 'reminder_alerts_question.dart';
import 'reminder_for_choice.dart';
import 'reminder_now_on_resume.dart';
import 'reminder_time_grid.dart';
import 'reminder_time_picker.dart';
import 'reminder_words.dart';

typedef _Added = ({Reminder reminder, bool first});

/// A new reminder: what, when and, in a chat, for whom.
class NewReminderSheet extends ConsumerStatefulWidget {
  const NewReminderSheet({super.key, this.chat, this.message});

  /// The chat it is made in; without one it is always private.
  final ReminderChat? chat;

  /// A chat message that fills in the text.
  final String? message;

  /// Shows the sheet, says that the reminder is set and, after the very first
  /// one, asks for the alerts. Null when the sheet was closed.
  static Future<Reminder?> show(
    BuildContext context, {
    ReminderChat? chat,
    String? message,
  }) async {
    // The message it was opened from can leave the list meanwhile: the keyboard
    // alone scrolls it away. Its page stays.
    final page = ModalRoute.of(context)?.subtreeContext ?? context;
    final here = reminderPageCheck(context);
    final clock = ProviderScope.containerOf(
      context,
      listen: false,
    ).read(reminderClockProvider);
    final added = await RelaySheet.show<_Added>(
      context,
      title: AppLocalizations.of(context).remindersNew,
      // It stays open while it saves.
      draggable: false,
      child: NewReminderSheet(chat: chat, message: message),
    );
    if (added == null) return null;
    if (added.first && page.mounted && here()) {
      await askForReminderAlerts(page, here);
    }
    if (page.mounted && here()) {
      RelaySnackbar.show(
        page,
        message: AppLocalizations.of(page)
            .remindersSetFor(reminderWhen(page, added.reminder.dueAt, clock())),
      );
    }
    return added.reminder;
  }

  @override
  ConsumerState<NewReminderSheet> createState() => _NewReminderSheetState();
}

class _NewReminderSheetState extends ConsumerState<NewReminderSheet> {
  late final TextEditingController _text = TextEditingController(
    text: reminderTextFromMessage(widget.message ?? ''),
  );
  final FocusNode _textFocus = FocusNode();
  final GlobalKey _whenKey = GlobalKey();

  ReminderQuickTime? _quick;
  DateTime? _at;
  bool _shared = false;
  bool _busy = false;

  /// Whether something was written that closing would lose. The text of a
  /// message that was only filled in doesn't count.
  bool _dirty = false;
  late final String _filledIn;
  bool _asking = false;
  String? _textError;
  String? _timeError;
  String? _error;

  @override
  void initState() {
    super.initState();
    _filledIn = cleanReminderText(_text.text);
    _text.addListener(_syncDirty);
  }

  @override
  void dispose() {
    _text.removeListener(_syncDirty);
    _text.dispose();
    _textFocus.dispose();
    super.dispose();
  }

  void _syncDirty() {
    final text = cleanReminderText(_text.text);
    final dirty = text.isNotEmpty && text != _filledIn;
    if (dirty != _dirty) setState(() => _dirty = dirty);
  }

  Future<void> _confirmDiscard() async {
    if (_busy || _asking) return;
    if (!_dirty) {
      Navigator.of(context).pop();
      return;
    }
    _asking = true;
    final l10n = AppLocalizations.of(context);
    try {
      final discard = await RelayDialog.confirm(
        context,
        title: l10n.remindersDiscardTitle,
        body: l10n.remindersDiscardBody,
        confirmLabel: l10n.remindersDiscardConfirm,
        cancelLabel: l10n.remindersDiscardKeep,
        destructive: true,
      );
      if (discard && mounted) Navigator.of(context).pop();
    } finally {
      _asking = false;
    }
  }

  void _choose(DateTime at, {ReminderQuickTime? quick}) => setState(() {
    _at = at;
    _quick = quick;
    _timeError = null;
    _error = null;
  });

  Future<void> _pick() async {
    _textFocus.unfocus();
    final clock = ref.read(reminderClockProvider);
    final at = await pickReminderTime(context, now: clock(), initial: _at);
    if (at == null || !mounted) return;
    if (at.isAfter(clock())) return _choose(at);
    setState(() {
      _at = null;
      _quick = null;
      _timeError = AppLocalizations.of(context).remindersErrorTimePast;
    });
  }

  Future<void> _set() async {
    if (_busy) return;
    final l10n = AppLocalizations.of(context);
    final at = _at;
    final problem = reminderTextProblem(cleanReminderText(_text.text));
    if (problem != null || at == null) {
      setState(() {
        _textError = problem == null
            ? null
            : reminderProblemText(l10n, problem);
        _timeError = at == null
            ? _timeError ?? l10n.remindersErrorNoTime
            : null;
      });
      _showMistake();
      return;
    }
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      final reminder = await ref
          .read(reminderActionsProvider.notifier)
          .add(text: _text.text, dueAt: at, chat: widget.chat, shared: _shared);
      if (!mounted) return;
      final first = isFirstReminder(ref, reminder.id);
      final result = (reminder: reminder, first: first);
      final sheet = ModalRoute.of(context);
      if (sheet == null || sheet.isCurrent) {
        Navigator.of(context).pop(result);
      } else if (sheet.isActive) {
        // Another page came over it: only the sheet goes.
        Navigator.of(context).removeRoute(sheet, result);
      }
    } on Object catch (error) {
      if (!mounted) return;
      final text = reminderErrorText(l10n, error);
      setState(() {
        _busy = false;
        switch (error) {
          case ReminderFailure(
            problem: ReminderProblem.textEmpty || ReminderProblem.textTooLong,
          ):
            _textError = text;
          case ReminderFailure(problem: ReminderProblem.timePast):
            _timeError = text;
            _at = null;
            _quick = null;
          default:
            _error = text;
        }
      });
      _showMistake();
    }
  }

  /// On a small phone what is missing stands above the edge.
  void _showMistake() {
    if (_textError != null) {
      _textFocus.requestFocus();
    } else if (_timeError != null) {
      _textFocus.unfocus();
      WidgetsBinding.instance.addPostFrameCallback((_) {
        final when = _whenKey.currentContext;
        if (when == null || !when.mounted) return;
        Scrollable.ensureVisible(
          when,
          duration: RelayMotion.of(when, RelayMotion.short),
        );
      });
    }
  }

  @override
  Widget build(BuildContext context) =>
      ReminderNowOnResume(child: _sheet(context));

  Widget _sheet(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final now = ref.watch(reminderNowProvider);
    // Keeps both open: the list for [isFirstReminder], and the change.
    ref
      ..watch(remindersProvider.select((list) => list.hasValue))
      ..watch(reminderActionsProvider);
    final chat = widget.chat;
    final person = chat == null ? '' : reminderPerson(context, chat.peerHandle);
    final error = _error;
    return PopScope(
      canPop: !_busy && !_dirty,
      onPopInvokedWithResult: (didPop, _) {
        if (didPop || _busy) return;
        unawaited(_confirmDiscard());
      },
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          RelayTextField(
            label: l10n.remindersTextLabel,
            controller: _text,
            focusNode: _textFocus,
            error: _textError,
            readOnly: _busy,
            autofocus: _text.text.isEmpty,
            textCapitalization: TextCapitalization.sentences,
            // One line of text that wraps; Enter closes the keyboard.
            keyboardType: TextInputType.text,
            textInputAction: TextInputAction.done,
            maxLines: 3,
            onChanged: (_) {
              if (_textError != null) setState(() => _textError = null);
            },
          ),
          const SizedBox(height: RelaySpacing.lg),
          _Heading(l10n.remindersWhenLabel, key: _whenKey),
          ReminderTimeGrid(
            options: reminderQuickTimes(now),
            selected: _quick,
            picked: _at != null && _quick == null,
            onQuick: _busy
                ? null
                : (option) => _choose(
                    reminderQuickTimeAt(
                      option,
                      ref.read(reminderClockProvider)(),
                    ),
                    quick: option.kind,
                  ),
            onPick: _busy ? null : _pick,
          ),
          _TimeLine(
            text: switch (_at) {
              final at? => reminderWhen(context, at, now),
              null => null,
            },
            error: _timeError,
          ),
          if (chat != null && chat.canShare) ...[
            const SizedBox(height: RelaySpacing.lg),
            _Heading(l10n.remindersForLabel),
            ReminderForChoice(
              shared: _shared,
              onChanged: _busy
                  ? null
                  : (shared) => setState(() {
                      _shared = shared;
                      _error = null;
                    }),
            ),
            const SizedBox(height: RelaySpacing.sm),
            _Note(
              _shared
                  ? l10n.remindersBothNote(person)
                  : l10n.remindersOnlyMeNote,
            ),
          ],
          const SizedBox(height: RelaySpacing.xl),
          if (error != null) ...[
            RelayBanner(message: error, kind: RelayBannerKind.error),
            const SizedBox(height: RelaySpacing.lg),
          ],
          RelayButton(
            label: l10n.remindersActionSet,
            size: RelayButtonSize.large,
            expand: true,
            loading: _busy,
            onPressed: () => unawaited(_set()),
          ),
          const SizedBox(height: RelaySpacing.xs),
          RelayButton(
            label: l10n.actionCancel,
            variant: RelayButtonVariant.text,
            expand: true,
            onPressed: _busy ? null : () => Navigator.of(context).pop(),
          ),
        ],
      ),
    );
  }
}

class _Heading extends StatelessWidget {
  const _Heading(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.only(bottom: RelaySpacing.sm),
    child: Semantics(
      header: true,
      child: Text(text, style: Theme.of(context).textTheme.titleSmall),
    ),
  );
}

class _Note extends StatelessWidget {
  const _Note(this.text);

  final String text;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Text(
      text,
      style: theme.textTheme.bodyMedium?.copyWith(
        color: theme.colorScheme.onSurfaceVariant,
      ),
    );
  }
}

/// The chosen time in words, or what is wrong with it. A screen reader says it
/// after every choice.
class _TimeLine extends StatelessWidget {
  const _TimeLine({required this.text, required this.error});

  final String? text;
  final String? error;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final error = this.error;
    final text = this.text;
    if (error == null && text == null) return const SizedBox.shrink();
    return Semantics(
      liveRegion: true,
      container: true,
      child: Padding(
        padding: const EdgeInsets.only(top: RelaySpacing.sm),
        child: error == null
            ? _Note(text!)
            : Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Icon(
                    Icons.error_rounded,
                    size: RelaySize.iconStatus,
                    color: theme.colorScheme.error,
                  ),
                  const SizedBox(width: RelaySpacing.xs),
                  Expanded(
                    child: Text(
                      error,
                      style: theme.textTheme.bodyMedium?.copyWith(
                        color: theme.colorScheme.error,
                      ),
                    ),
                  ),
                ],
              ),
      ),
    );
  }
}
