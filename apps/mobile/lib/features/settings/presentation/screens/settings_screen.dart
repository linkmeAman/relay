import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_avatar.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_empty_view.dart';
import '../../../../core/ui/components/relay_list_tile.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/home_controller.dart';
import '../../application/lookup_controller.dart';

/// Settings tab: account card, devices, user lookup and sign out (UID-025).
class SettingsScreen extends ConsumerWidget {
  const SettingsScreen({super.key, this.onSignOut});

  final VoidCallback? onSignOut;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final home = ref.watch(homeControllerProvider);
    return SingleChildScrollView(
      keyboardDismissBehavior: ScrollViewKeyboardDismissBehavior.onDrag,
      padding: const EdgeInsets.all(RelaySpacing.lg),
      child: Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(
            maxWidth: RelayLayout.maxContentWidth,
          ),
          child: home.when(
            loading: () => RelayLoadingView(label: l10n.homeLoading),
            error: (error, stackTrace) => _HomeError(error: error),
            data: (data) => _HomeBody(data: data, onSignOut: onSignOut),
          ),
        ),
      ),
    );
  }
}

class _HomeError extends ConsumerWidget {
  const _HomeError({required this.error});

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
            onPressed: () => ref.invalidate(homeControllerProvider),
          ),
        ],
      ],
    );
  }
}

class _HomeBody extends ConsumerWidget {
  const _HomeBody({required this.data, this.onSignOut});

  final HomeData data;
  final VoidCallback? onSignOut;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(l10n.homeSignedIn, style: Theme.of(context).textTheme.titleLarge),
        const SizedBox(height: RelaySpacing.md),
        ExpansionTile(
          title: Text(l10n.homeTechnicalDetails),
          tilePadding: EdgeInsets.zero,
          childrenPadding: const EdgeInsets.only(bottom: RelaySpacing.md),
          children: [
            _IdentityRow(
              label: l10n.homeLabelUser,
              value: data.identity.userId,
            ),
            _IdentityRow(
              label: l10n.homeLabelDevice,
              value: data.identity.deviceId,
            ),
            _IdentityRow(
              label: l10n.homeLabelSession,
              value: data.identity.sessionId,
            ),
          ],
        ),
        const SizedBox(height: RelaySpacing.xl),
        Row(
          children: [
            Expanded(
              child: Text(
                l10n.devicesTitle,
                style: Theme.of(context).textTheme.titleMedium,
              ),
            ),
            Text(
              l10n.devicesCount(data.devices.length),
              style: Theme.of(context).textTheme.labelMedium,
            ),
            IconButton(
              tooltip: l10n.actionRefresh,
              onPressed: () => ref.invalidate(homeControllerProvider),
              icon: const Icon(Icons.refresh),
            ),
          ],
        ),
        const SizedBox(height: RelaySpacing.sm),
        if (data.devices.isEmpty)
          RelayEmptyView(icon: Icons.devices_outlined, title: l10n.devicesEmpty)
        else
          ...data.devices.map(
            (device) => _DeviceCard(
              id: device.id,
              label: device.label,
              platform: device.platform,
              current: device.current,
            ),
          ),
        const SizedBox(height: RelaySpacing.xl),
        const _LookupPanel(),
        if (onSignOut != null) ...[
          const SizedBox(height: RelaySpacing.xxl),
          const Divider(),
          const SizedBox(height: RelaySpacing.sm),
          RelayButton(
            label: l10n.actionSignOut,
            variant: RelayButtonVariant.text,
            onPressed: () => _confirmSignOut(context, l10n, onSignOut!),
          ),
        ],
      ],
    );
  }

  Future<void> _confirmSignOut(
    BuildContext context,
    AppLocalizations l10n,
    VoidCallback onSignOut,
  ) async {
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (dialogContext) => AlertDialog(
        title: Text(l10n.signOutTitle),
        content: Text(l10n.signOutBody),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(dialogContext).pop(false),
            child: Text(l10n.actionCancel),
          ),
          TextButton(
            onPressed: () => Navigator.of(dialogContext).pop(true),
            child: Text(l10n.actionSignOut),
          ),
        ],
      ),
    );
    if (confirmed == true) onSignOut();
  }
}

class _IdentityRow extends StatelessWidget {
  const _IdentityRow({required this.label, required this.value});

  final String label;
  final String value;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: RelaySpacing.xs),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          SizedBox(
            width: RelaySpacing.xxl * 2,
            child: Text(label, style: Theme.of(context).textTheme.labelLarge),
          ),
          Expanded(child: SelectableText(value)),
        ],
      ),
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
    final failure = await ref.read(homeControllerProvider.notifier).revoke(id);
    if (!context.mounted || failure == null) return;
    ScaffoldMessenger.of(context)
        .showSnackBar(SnackBar(content: Text(relayFailureText(l10n, failure))));
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final icon = platform == 'ios' ? Icons.phone_iphone : Icons.phone_android;
    return Padding(
      padding: const EdgeInsets.only(bottom: RelaySpacing.sm),
      child: Card(
        child: RelayListTile(
          leadingIcon: icon,
          title: label,
          subtitle: current
              ? l10n.devicesThisDevice
              : platform == 'ios'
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

class _LookupPanel extends ConsumerStatefulWidget {
  const _LookupPanel();

  @override
  ConsumerState<_LookupPanel> createState() => _LookupPanelState();
}

class _LookupPanelState extends ConsumerState<_LookupPanel> {
  final _handle = TextEditingController();

  @override
  void dispose() {
    _handle.dispose();
    super.dispose();
  }

  Future<void> _lookup() async {
    final handle = _handle.text.trim();
    if (handle.isEmpty) return;
    await ref.read(lookupControllerProvider.notifier).lookup(handle);
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final state = ref.watch(lookupControllerProvider);
    final result = state.result;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(l10n.lookupTitle, style: Theme.of(context).textTheme.titleMedium),
        const SizedBox(height: RelaySpacing.sm),
        Row(
          children: [
            Expanded(
              child: RelayTextField(
                label: l10n.fieldHandle,
                controller: _handle,
                prefixText: '@',
                textInputAction: TextInputAction.search,
                enabled: !state.busy,
                onSubmitted: (_) => _lookup(),
              ),
            ),
            const SizedBox(width: RelaySpacing.sm),
            IconButton.filled(
              tooltip: l10n.actionLookUp,
              onPressed: state.busy ? null : _lookup,
              icon: const Icon(Icons.search),
            ),
          ],
        ),
        const SizedBox(height: RelaySpacing.sm),
        if (state.busy)
          RelayLoadingView(label: l10n.lookupBusy)
        else if (state.notFound)
          RelayEmptyView(
            icon: Icons.person_search_outlined,
            title: l10n.lookupNotFound,
          )
        else if (state.failure != null)
          RelayBanner(
            message: relayFailureText(l10n, state.failure!),
            kind: RelayBannerKind.error,
          )
        else if (result != null)
          Card(
            child: ListTile(
              leading: RelayAvatar(handle: result.handle),
              title: Text('@${result.handle}'),
              subtitle: SelectableText(result.userId),
            ),
          ),
      ],
    );
  }
}
