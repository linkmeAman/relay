import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_icon_button.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/components/relay_sheet.dart';
import '../chat_extras.dart';

/// The + next to the message box: what else can be sent or started in this
/// chat. There is none when no other feature offers something.
class ChatAddButton extends ConsumerWidget {
  const ChatAddButton({super.key, required this.conversationId});

  final String conversationId;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final extras = ref.watch(chatExtrasProvider);
    if (extras == null) return const SizedBox.shrink();
    final l10n = AppLocalizations.of(context);
    return RelayIconButton(
      icon: Icons.add_rounded,
      tooltip: l10n.chatAdd,
      onPressed: () async {
        FocusScope.of(context).unfocus();
        final chosen = await RelaySheet.show<ChatExtraAction>(
          context,
          title: l10n.chatAdd,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              for (final action in extras.actions(context, conversationId))
                Builder(
                  builder: (context) => RelaySettingsRow(
                    title: action.label,
                    icon: action.icon,
                    onTap: () => Navigator.of(context).pop(action),
                  ),
                ),
            ],
          ),
        );
        if (context.mounted) chosen?.onTap();
      },
    );
  }
}
