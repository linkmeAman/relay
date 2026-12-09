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
/// Send, enabled for non-blank text up to 8,192 UTF-8 bytes. The draft lives
/// in this widget's state, so it survives rebuilds but not leaving the chat.
/// Only the text that was sent is cleared, and only once the engine stored
/// it; a failure keeps the text and says why.
class Composer extends ConsumerStatefulWidget {
  const Composer({super.key, required this.conversationId, this.onSent});

  final String conversationId;

  /// Called after a successful send, e.g. to return to the newest message.
  final VoidCallback? onSent;

  @override
  ConsumerState<Composer> createState() => _ComposerState();
}

class _ComposerState extends ConsumerState<Composer> {
  final _text = TextEditingController();

  @override
  void initState() {
    super.initState();
    _text.addListener(_onChanged);
  }

  @override
  void dispose() {
    _text.removeListener(_onChanged);
    _text.dispose();
    super.dispose();
  }

  void _onChanged() => setState(() {});

  Future<void> _send() async {
    final l10n = AppLocalizations.of(context);
    RelayHaptics.sent();
    final submitted = _text.text;
    final result = await ref
        .read(composerProvider(widget.conversationId).notifier)
        .send(submitted);
    if (!mounted) return;
    switch (result) {
      case SendSucceeded():
        _removeSubmitted(submitted);
        widget.onSent?.call();
      case SendFailed(:final failure):
        RelaySnackbar.show(context, message: relayFailureText(l10n, failure));
      case SendSkipped():
        break;
    }
  }

  /// Clears the field only if it still holds [submitted]; text typed during
  /// the send stays, minus the submitted prefix when it starts with it.
  void _removeSubmitted(String submitted) {
    final current = _text.value;
    if (current.text == submitted) {
      _text.clear();
      return;
    }
    if (!current.text.startsWith(submitted)) return;
    final rest = current.text.substring(submitted.length);
    final offset = (current.selection.baseOffset - submitted.length).clamp(
      0,
      rest.length,
    );
    _text.value = TextEditingValue(
      text: rest,
      selection: TextSelection.collapsed(offset: offset),
    );
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final scheme = Theme.of(context).colorScheme;
    final sending = ref.watch(
      composerProvider(widget.conversationId).select((state) => state.sending),
    );
    final text = _text.text;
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
