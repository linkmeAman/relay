import 'package:material_ui/material_ui.dart';

import '../../core/l10n/app_localizations.dart';
import '../../core/ui/components/relay_empty_view.dart';

/// What the Chats tab shows until the chat screens exist (UID-017). A later
/// task replaces it with the real conversation list.
class ChatsPlaceholder extends StatelessWidget {
  const ChatsPlaceholder({super.key});

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return Center(
      child: RelayEmptyView(
        icon: Icons.chat_bubble_outline,
        title: l10n.chatUnavailable,
        message: l10n.chatUnavailableBody,
      ),
    );
  }
}
