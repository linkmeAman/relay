import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_empty_view.dart';
import '../../../../core/ui/components/relay_list_tile.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/devices_controller.dart';

/// Where the account is signed in, with revoke for the other devices
/// (`design/15` §2, UID-025). P5 brings the final layout.
class DevicesScreen extends ConsumerWidget {
  const DevicesScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final devices = ref.watch(devicesControllerProvider);
    return RelayScaffold(
      title: l10n.devicesTitle,
      child: devices.when(
        loading: () => RelayLoadingView(label: l10n.devicesLoading),
        error: (error, stackTrace) => _DevicesError(error: error),
        data: (items) => _DevicesBody(
          devices: [
            for (final device in items)
              _DeviceCard(
                id: device.id,
                label: device.label,
                platform: device.platform,
                current: device.current,
              ),
          ],
        ),
      ),
    );
  }
}

class _DevicesError extends ConsumerWidget {
  const _DevicesError({required this.error});

  final Object error;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final retryable = relayFailureRetryable(error);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        RelayBanner(
          message: relayFailureText(
            l10n,
            error is RelayFailure
                ? error as RelayFailure
                : const RelayFailure(RelayErrorCode.internal),
          ),
          kind: RelayBannerKind.error,
        ),
        if (retryable) ...[
          const SizedBox(height: RelaySpacing.md),
          RelayButton(
            label: l10n.actionRetry,
            onPressed: () => ref.invalidate(devicesControllerProvider),
          ),
        ],
      ],
    );
  }
}

class _DevicesBody extends ConsumerWidget {
  const _DevicesBody({required this.devices});

  final List<_DeviceCard> devices;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          children: [
            Expanded(
              child: Text(
                l10n.devicesCount(devices.length),
                style: Theme.of(context).textTheme.labelMedium,
              ),
            ),
            IconButton(
              tooltip: l10n.actionRefresh,
              onPressed: () => ref.invalidate(devicesControllerProvider),
              icon: const Icon(Icons.refresh_rounded),
            ),
          ],
        ),
        const SizedBox(height: RelaySpacing.sm),
        if (devices.isEmpty)
          RelayEmptyView(
            icon: Icons.devices_other_rounded,
            title: l10n.devicesEmpty,
          )
        else
          ...devices,
      ],
    );
  }
}

class _DeviceCard extends ConsumerWidget {
  const _DeviceCard({
    required this.id,
    required this.label,
    required this.platform,
    required this.current,
  });

  final String id;
  final String label;
  final String platform;
  final bool current;

  Future<void> _revoke(BuildContext context, WidgetRef ref) async {
    final l10n = AppLocalizations.of(context);
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (dialogContext) => AlertDialog(
        title: Text(l10n.revokeDeviceTitle),
        content: Text(l10n.revokeDeviceBody(label)),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(dialogContext).pop(false),
            child: Text(l10n.actionCancel),
          ),
          TextButton(
            onPressed: () => Navigator.of(dialogContext).pop(true),
            child: Text(l10n.actionRevoke),
          ),
        ],
      ),
    );
    if (confirmed != true || !context.mounted) return;
    final failure = await ref
        .read(devicesControllerProvider.notifier)
        .revoke(id);
    if (!context.mounted || failure == null) return;
    ScaffoldMessenger.of(context)
        .showSnackBar(SnackBar(content: Text(relayFailureText(l10n, failure))));
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final ios = platform == 'ios';
    return Padding(
      padding: const EdgeInsets.only(bottom: RelaySpacing.sm),
      child: Card(
        child: RelayListTile(
          leadingIcon: ios
              ? Icons.phone_iphone_rounded
              : Icons.phone_android_rounded,
          title: label,
          subtitle: current
              ? l10n.devicesThisDevice
              : ios
              ? l10n.devicesPlatformIos
              : l10n.devicesPlatformAndroid,
          trailing: current
              ? null
              : RelayButton(
                  label: l10n.actionRevoke,
                  variant: RelayButtonVariant.text,
                  onPressed: () => _revoke(context, ref),
                ),
        ),
      ),
    );
  }
}
