import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_icon_button.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/feedback/relay_haptics.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/chat_providers.dart';
import 'chat_add_button.dart';

/// The message composer of a chat (`design/14` §3.3): a 1–6 line field and
/// Send, enabled for non-blank text up to 8,192 UTF-8 bytes. The unsent text
/// lives in [composerProvider], which also has it saved on the phone (ADR-061);
/// this widget only holds the field's controller (UID-034). Only the text that
/// was sent is cleared, and only once the engine stored it; a failure keeps the
/// text and says why.
class Composer extends ConsumerStatefulWidget {
  const Composer({
    super.key,
    required this.conversationId,
    this.onSent,
    this.blockedHandle,
    this.peerDeleted = false,
    this.above,
  });

  final String conversationId;

  /// Called after a successful send, e.g. to return to the newest message.
  final VoidCallback? onSent;

  /// Who was blocked, while the box has to stay in that chat; the line under
  /// the field says so too (ADR-063).
  final String? blockedHandle;
  final bool peerDeleted;

  /// A line over the field. It moves with the box when room is short.
  final Widget? above;

  @override
  ConsumerState<Composer> createState() => _ComposerState();
}

class _ComposerState extends ConsumerState<Composer> {
  late final TextEditingController _text;

  /// The route this chat is in, and whether it was in front at the last look.
  ModalRoute<Object?>? _route;
  bool _wasInFront = true;

  /// Whether nothing lies over this chat and it isn't closing.
  bool get _inFront => _route?.isCurrent ?? true;

  /// Whether this chat is on its way out; it may still be moving.
  bool get _isClosing => _route?.isActive == false;

  /// Kept, because [dispose] may not read a provider. An account change gives
  /// it another account's text, but the object stays.
  late final ComposerController _composer;

  @override
  void initState() {
    super.initState();
    final composer = composerProvider(widget.conversationId);
    _composer = ref.read(composer.notifier);
    final ComposerState(:text, :failure) = ref.read(composer);
    _text = TextEditingController(text: text)..addListener(_onChanged);
    if (failure != null) {
      // From before this screen opened: it is not shown any more.
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _composer.takeFailure();
      });
    }
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _route = ModalRoute.of(context);
    final cameBack = _inFront && !_wasInFront;
    final wentAway = !_inFront && _wasInFront;
    _wasInFront = _inFront;
    if (wentAway) _isClosing ? _composer.leave() : _composer.saveNow();
    if (cameBack) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _showFailure();
      });
    }
  }

  @override
  void dispose() {
    _composer.leave();
    _text.removeListener(_onChanged);
    _text.dispose();
    super.dispose();
  }

  void _onChanged() => _composer.edit(_text.text);

  Future<void> _send() async {
    if (widget.peerDeleted) return;
    RelayHaptics.sent();
    final result = await _composer.send(_text.text);
    if (mounted && result is SendSucceeded) widget.onSent?.call();
  }

  Future<void> _tryAgain() async {
    final result = await _composer.tryAgain();
    if (mounted && result is SendSucceeded) widget.onSent?.call();
  }

  /// Says why a send failed, also when an earlier screen of this chat sent it.
  /// The message would show on whatever is in front, so while something lies
  /// over this chat the failure waits, and a closing chat leaves it alone.
  void _showFailure() {
    if (!_inFront) return;
    final failure = _composer.takeFailure();
    if (failure == null) return;
    RelaySnackbar.show(
      context,
      message: relayFailureText(AppLocalizations.of(context), failure),
    );
  }

  /// Follows a change that didn't come from the field: the stored text was read,
  /// sent text was removed, or the account ended. The cursor keeps its distance
  /// to the end, and so does a half-composed word that lies behind what was
  /// removed.
  void _show(String text) {
    final current = _text.value;
    if (current.text == text) return;
    final removed = current.text.length - text.length;
    final offset = current.selection.isValid
        ? current.selection.baseOffset - removed
        : text.length;
    final composing = current.composing;
    final keepsWord =
        composing.isValid &&
        removed > 0 &&
        composing.start >= removed &&
        current.text.endsWith(text);
    _text.value = TextEditingValue(
      text: text,
      selection: TextSelection.collapsed(offset: offset.clamp(0, text.length)),
      composing: keepsWord
          ? TextRange(
              start: composing.start - removed,
              end: composing.end - removed,
            )
          : TextRange.empty,
    );
  }

  String _noticeText(AppLocalizations l10n, ComposerNotice notice) {
    final text = switch (notice) {
      ComposerNotice.unreadable => l10n.composerDraftUnreadable,
      ComposerNotice.sendUnanswered => l10n.composerSendUnanswered,
      ComposerNotice.notSaved => l10n.composerDraftNotSaved,
      ComposerNotice.tooLong => l10n.composerDraftTooLong,
    };
    final blocked = widget.blockedHandle;
    return blocked == null ? text : l10n.composerBlockedNotice(blocked, text);
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final scheme = Theme.of(context).colorScheme;
    final composer = composerProvider(widget.conversationId);
    ref.listen(
      composer.select((state) => state.text),
      (_, text) => _show(text),
    );
    ref.listen(composer.select((state) => state.failure), (_, failure) {
      if (failure != null) _showFailure();
    });
    final ComposerState(:text, :sending, :takesText, :notice, :tryingAgain) =
        ref.watch(composer);
    final bytes = ComposerController.byteLength(text);
    final tooLong = bytes > ComposerController.maxBytes;
    final canSend =
        !widget.peerDeleted &&
        takesText &&
        text.trim().isNotEmpty &&
        !tooLong &&
        !sending;
    return ColoredBox(
      color: scheme.surfaceContainer,
      child: SafeArea(
        top: false,
        // Moves only when the chat has less room than the box needs.
        child: SingleChildScrollView(
          primary: false,
          child: Padding(
            padding: const EdgeInsets.symmetric(
              horizontal: RelaySpacing.md,
              vertical: RelaySpacing.sm,
            ),
            child: Center(
              child: ConstrainedBox(
                constraints: const BoxConstraints(
                  maxWidth: RelayLayout.listWidth,
                ),
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    ?widget.above,
                    Row(
                      // The field keeps its focus when lines come and go.
                      key: const ValueKey('field'),
                      crossAxisAlignment: CrossAxisAlignment.end,
                      children: [
                        if (!widget.peerDeleted && widget.blockedHandle == null)
                          ChatAddButton(conversationId: widget.conversationId),
                        Expanded(
                          child: RelayTextField(
                            label: l10n.composerHint,
                            controller: _text,
                            minLines: 1,
                            maxLines: 6,
                            readOnly: !takesText,
                            keyboardType: TextInputType.multiline,
                            textInputAction: TextInputAction.newline,
                            textCapitalization: TextCapitalization.sentences,
                            helper:
                                !tooLong && bytes > ComposerController.warnBytes
                                ? l10n.composerBytesLeft(
                                    ComposerController.maxBytes - bytes,
                                  )
                                : null,
                            error: tooLong ? l10n.composerTooLong : null,
                          ),
                        ),
                        const SizedBox(width: RelaySpacing.sm),
                        RelayIconButton(
                          icon: Icons.send_rounded,
                          tooltip: l10n.actionSend,
                          style: RelayIconButtonStyle.filled,
                          onPressed: canSend ? _send : null,
                        ),
                      ],
                    ),
                    if (widget.peerDeleted)
                      _NoticeLine(
                        message: l10n.deletedCannotMessage,
                        actionLabel: null,
                        onAction: null,
                      ),
                    // Not on a chat that is closing: its account may have ended,
                    // and then the text can't be read for a good reason.
                    if (notice != null && !_isClosing)
                      _NoticeLine(
                        message: _noticeText(l10n, notice),
                        actionLabel: switch (notice) {
                          ComposerNotice.unreadable ||
                          ComposerNotice.sendUnanswered => l10n.actionTryAgain,
                          ComposerNotice.notSaved ||
                          ComposerNotice.tooLong => null,
                        },
                        onAction: tryingAgain ? null : _tryAgain,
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

/// The line under the message box (`design/14` §3.3), with an icon next to the
/// words (UID-013). It is a live region, so a screen reader says it once, when
/// it appears. While its action runs the button keeps its place.
class _NoticeLine extends StatelessWidget {
  const _NoticeLine({
    required this.message,
    required this.actionLabel,
    required this.onAction,
  });

  final String message;
  final String? actionLabel;
  final VoidCallback? onAction;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final color = theme.colorScheme.onSurface;
    return Padding(
      padding: const EdgeInsets.only(
        top: RelaySpacing.xs,
        left: RelaySpacing.lg,
      ),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Semantics(
            liveRegion: true,
            container: true,
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Icon(
                  Icons.warning_rounded,
                  size: RelaySize.iconStatus,
                  color: color,
                ),
                const SizedBox(width: RelaySpacing.xs),
                Expanded(
                  child: Text(
                    message,
                    style: theme.textTheme.bodySmall?.copyWith(color: color),
                  ),
                ),
              ],
            ),
          ),
          if (actionLabel case final label?)
            Align(
              alignment: AlignmentDirectional.centerEnd,
              child: RelayButton(
                label: label,
                variant: RelayButtonVariant.text,
                onPressed: onAction,
              ),
            ),
        ],
      ),
    );
  }
}
