import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_icon_button.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/feedback/relay_haptics.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/chat_providers.dart';

/// The message composer of a chat (`design/14` §3.3): a 1–6 line field and
/// Send, enabled for non-blank text up to 8,192 UTF-8 bytes. The unsent text
/// lives in [composerProvider], so it survives leaving the chat; this widget
/// only holds the field's controller (UID-034). Only the text that was sent is
/// cleared, and only once the engine stored it; a failure keeps the text and
/// says why.
class Composer extends ConsumerStatefulWidget {
  const Composer({super.key, required this.conversationId, this.onSent});

  final String conversationId;

  /// Called after a successful send, e.g. to return to the newest message.
  final VoidCallback? onSent;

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

  ComposerController get _composer =>
      ref.read(composerProvider(widget.conversationId).notifier);

  @override
  void initState() {
    super.initState();
    final ComposerState(:text, :failure) = ref.read(
      composerProvider(widget.conversationId),
    );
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
    _wasInFront = _inFront;
    if (cameBack) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _showFailure();
      });
    }
  }

  @override
  void dispose() {
    _text.removeListener(_onChanged);
    _text.dispose();
    super.dispose();
  }

  void _onChanged() => _composer.edit(_text.text);

  Future<void> _send() async {
    RelayHaptics.sent();
    final result = await _composer.send(_text.text);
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

  /// Follows a change that didn't come from the field: sent text was removed,
  /// or the account ended. The cursor keeps its distance to the end.
  void _show(String text) {
    final current = _text.value;
    if (current.text == text) return;
    final offset =
        current.selection.baseOffset - (current.text.length - text.length);
    _text.value = TextEditingValue(
      text: text,
      selection: TextSelection.collapsed(offset: offset.clamp(0, text.length)),
    );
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
    final ComposerState(:text, :sending) = ref.watch(composer);
    final bytes = ComposerController.byteLength(text);
    final tooLong = bytes > ComposerController.maxBytes;
    final canSend = text.trim().isNotEmpty && !tooLong && !sending;
    return ColoredBox(
      color: scheme.surfaceContainer,
      child: SafeArea(
        top: false,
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
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.end,
                children: [
                  Expanded(
                    child: RelayTextField(
                      label: l10n.composerHint,
                      controller: _text,
                      minLines: 1,
                      maxLines: 6,
                      keyboardType: TextInputType.multiline,
                      textInputAction: TextInputAction.newline,
                      textCapitalization: TextCapitalization.sentences,
                      helper: !tooLong && bytes > ComposerController.warnBytes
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
            ),
          ),
        ),
      ),
    );
  }
}
