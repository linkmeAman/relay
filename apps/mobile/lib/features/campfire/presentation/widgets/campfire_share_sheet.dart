import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/components/relay_sheet.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/campfire_share.dart';

/// The choice of a chat for a solved puzzle. What it lists and how it sends
/// comes from [campfireChatPickerProvider].
abstract final class CampfireShareSheet {
  static Future<void> show(BuildContext context, String puzzleId) async {
    final l10n = AppLocalizations.of(context);
    final name = await RelaySheet.show<String>(
      context,
      title: l10n.campfireShare,
      child: _Chats(puzzleId),
    );
    if (name == null || !context.mounted) return;
    RelaySnackbar.show(context, message: l10n.campfireShared(name));
  }
}

class _Chats extends ConsumerStatefulWidget {
  const _Chats(this.puzzleId);

  final String puzzleId;

  @override
  ConsumerState<_Chats> createState() => _ChatsState();
}

class _ChatsState extends ConsumerState<_Chats> {
  /// One tap sends one card.
  bool _sending = false;
  Object? _error;
  String? _sharedName;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if ((ModalRoute.isCurrentOf(context) ?? false) && _sharedName != null) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!mounted || !(ModalRoute.of(context)?.isCurrent ?? false)) return;
        final name = _sharedName;
        if (name == null) return;
        _sharedName = null;
        Navigator.of(context).pop(name);
      });
    }
  }

  Future<void> _send(CampfireChat chat) async {
    final picker = ref.read(campfireChatPickerProvider);
    if (picker == null || _sending) return;
    setState(() {
      _sending = true;
      _error = null;
    });
    try {
      await picker.share(chat.id, widget.puzzleId);
    } on Object catch (error) {
      if (!mounted) return;
      setState(() {
        _sending = false;
        _error = error;
      });
      return;
    }
    if (!mounted) return;
    _sharedName = chat.name;
    // Not another page that came over the sheet meanwhile.
    if (ModalRoute.of(context)?.isCurrent ?? false) {
      Navigator.of(context).pop(chat.name);
    }
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final chats = ref.watch(campfireChatsProvider);
    String words(Object error) => relayFailureText(
      l10n,
      error is RelayFailure
          ? error
          : const RelayFailure(RelayErrorCode.unknown),
    );
    if (chats.isLoading) {
      return RelayLoadingView(label: l10n.campfireChatsLoading, compact: true);
    }
    if (chats.error case final error?) {
      return RelayBanner(
        kind: RelayBannerKind.error,
        message: words(error),
        actionLabel: l10n.actionRetry,
        onAction: () => ref.invalidate(campfireChatsProvider),
      );
    }
    final list = chats.value ?? const [];
    if (list.isEmpty) {
      return Text(
        l10n.campfireChatsEmpty,
        style: Theme.of(context).textTheme.bodyLarge,
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (_error case final error?) ...[
          RelayBanner(kind: RelayBannerKind.error, message: words(error)),
          const SizedBox(height: RelaySpacing.md),
        ],
        RelaySection(
          children: [
            for (final chat in list)
              RelaySettingsRow(
                title: chat.name,
                icon: Icons.chat_bubble_outline_rounded,
                onTap: _sending ? null : () => _send(chat),
              ),
          ],
        ),
      ],
    );
  }
}
