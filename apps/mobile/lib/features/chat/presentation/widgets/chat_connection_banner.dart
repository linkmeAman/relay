import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_connection_banner.dart';
import '../../application/chat_providers.dart';

/// The connection banner of Chats and a chat: it shows only after the engine
/// has not been live for 2 s, and never while live (UID-018, `design/12`
/// §5). After close 4012 it offers a reconnect tap (ADR-040), and after a
/// connection failure a retry tap (ADR-042, UID-023).
class ChatConnectionBanner extends ConsumerWidget {
  const ChatConnectionBanner({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final status = ref.watch(connectionStatusProvider);
    return RelayConnectionBanner(
      phase: switch (status.phase) {
        ChatConnection.live => RelayConnectionPhase.live,
        ChatConnection.connecting => RelayConnectionPhase.connecting,
        ChatConnection.updating => RelayConnectionPhase.updating,
        ChatConnection.offline => RelayConnectionPhase.offline,
        ChatConnection.serverUpdateNeeded =>
          RelayConnectionPhase.serverUpdateNeeded,
        ChatConnection.replaced => RelayConnectionPhase.replaced,
        ChatConnection.connectionFailed =>
          RelayConnectionPhase.connectionFailed,
      },
      notLiveFor: status.notLiveFor,
      threshold: ConnectionStatus.bannerThreshold,
      connectingLabel: l10n.connectionBanner,
      updatingLabel: l10n.connectionUpdating,
      offlineLabel: l10n.connectionOffline,
      serverUpdateLabel: l10n.connectionServerUpdateNeeded,
      replacedLabel: l10n.connectionReplaced,
      connectionFailedLabel: l10n.connectionFailed,
      actionHint: status.phase == ChatConnection.connectionFailed
          ? l10n.connectionRetry
          : l10n.connectionReconnect,
      // Reconnect or retry only; neither state signs out (ADR-040, ADR-042).
      onAction: () =>
          unawaited(ref.read(connectionStatusProvider.notifier).reconnect()),
    );
  }
}
