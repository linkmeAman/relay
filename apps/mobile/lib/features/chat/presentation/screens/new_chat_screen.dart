import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../../../core/validation/relay_validators.dart';
import '../../application/chat_providers.dart';

/// Opens a direct conversation by handle (UIA-039).
class NewChatScreen extends ConsumerStatefulWidget {
  const NewChatScreen({super.key});

  @override
  ConsumerState<NewChatScreen> createState() => _NewChatScreenState();
}

class _NewChatScreenState extends ConsumerState<NewChatScreen> {
  final _handle = TextEditingController();
  bool _submitted = false;

  @override
  void dispose() {
    _handle.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    setState(() => _submitted = true);
    final handle = _handle.text.trim();
    if (RelayValidators.handle(handle) != null) return;
    final conversation = await ref.read(newChatProvider.notifier).open(handle);
    if (!mounted || conversation == null) return;
    // Replaces New chat, so back from the chat returns to Chats
    // (`design/12` §4).
    context.pushReplacementNamed(
      AppRoutes.conversationName,
      pathParameters: {AppRoutes.conversationIdParam: conversation.id},
    );
  }

  void _onChanged(String value) {
    final lowered = RelayValidators.lowercasedHandle(value);
    if (lowered != value) {
      _handle.value = TextEditingValue(
        text: lowered,
        selection: TextSelection.collapsed(offset: lowered.length),
      );
    }
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final state = ref.watch(newChatProvider);
    final handleError = _submitted
        ? RelayValidators.handle(_handle.text.trim())
        : null;
    return RelayScaffold(
      title: l10n.newChatTitle,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          RelayBanner(message: l10n.newChatHint, kind: RelayBannerKind.info),
          const SizedBox(height: RelaySpacing.md),
          RelayTextField(
            label: l10n.fieldHandle,
            controller: _handle,
            prefixText: '@',
            error: state.isSelf
                ? l10n.newChatSelf
                : switch (handleError) {
                    null => null,
                    RelayFieldError.required => l10n.validationRequired,
                    _ => l10n.validationHandleInvalid,
                  },
            inputFormatters: [
              FilteringTextInputFormatter.allow(RegExp('[a-zA-Z0-9_]')),
            ],
            autofillHints: const [AutofillHints.username],
            textInputAction: TextInputAction.done,
            enabled: !state.busy,
            onChanged: _onChanged,
            onSubmitted: (_) => _submit(),
          ),
          if (state.notFound) ...[
            const SizedBox(height: RelaySpacing.md),
            RelayBanner(
              message: l10n.lookupNotFound,
              kind: RelayBannerKind.warning,
            ),
          ],
          if (state.failure != null && !state.notFound) ...[
            const SizedBox(height: RelaySpacing.md),
            RelayBanner(
              message: relayFailureText(l10n, state.failure!),
              kind: RelayBannerKind.error,
            ),
          ],
          const SizedBox(height: RelaySpacing.lg),
          RelayButton(
            label: l10n.actionStartChat,
            loading: state.busy,
            onPressed: _submit,
          ),
        ],
      ),
    );
  }
}
