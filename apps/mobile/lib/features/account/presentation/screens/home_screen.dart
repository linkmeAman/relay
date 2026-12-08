import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_empty_view.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/home_controller.dart';
import '../../application/lookup_controller.dart';

class HomeScreen extends ConsumerWidget {
  const HomeScreen({super.key, this.onSignOut});

  final VoidCallback? onSignOut;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final home = ref.watch(homeControllerProvider);
    return RelayScaffold(
      title: 'Relay',
      actions: [
        IconButton(
          tooltip: 'Sign out',
          icon: const Icon(Icons.logout),
          onPressed: onSignOut,
        ),
      ],
      child: home.when(
        loading: () => const RelayLoadingView(label: 'Loading your account'),
        error: (error, stackTrace) => _HomeError(error: error),
        data: (data) => _HomeBody(data: data),
      ),
    );
  }
}

class _HomeError extends ConsumerWidget {
  const _HomeError({required this.error});

  final Object error;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final retryable = relayFailureRetryable(error);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        RelayBanner(
          message: error is RelayFailure
              ? relayFailureText(error as RelayFailure)
              : relayFailureText(const RelayFailure(RelayErrorCode.internal)),
          kind: RelayBannerKind.error,
        ),
        if (retryable) ...[
          const SizedBox(height: RelaySpacing.md),
          RelayButton(
            label: 'Retry',
            onPressed: () => ref.invalidate(homeControllerProvider),
          ),
        ],
      ],
    );
  }
}

class _HomeBody extends StatelessWidget {
  const _HomeBody({required this.data});

  final HomeData data;

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text('Signed in', style: Theme.of(context).textTheme.titleLarge),
        const SizedBox(height: RelaySpacing.sm),
        _IdentityRow(label: 'User', value: data.identity.userId),
        _IdentityRow(label: 'Device', value: data.identity.deviceId),
        _IdentityRow(label: 'Session', value: data.identity.sessionId),
        const SizedBox(height: RelaySpacing.xl),
        Text('Devices', style: Theme.of(context).textTheme.titleMedium),
        const SizedBox(height: RelaySpacing.sm),
        if (data.devices.isEmpty)
          const RelayEmptyView(
            icon: Icons.inbox_outlined,
            title: 'No active devices.',
          )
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
      ],
    );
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
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (dialogContext) => AlertDialog(
        title: const Text('Revoke device?'),
        content: Text('Sign out $label? It will need to sign in again.'),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(dialogContext).pop(false),
            child: const Text('Cancel'),
          ),
          TextButton(
            onPressed: () => Navigator.of(dialogContext).pop(true),
            child: const Text('Revoke'),
          ),
        ],
      ),
    );
    if (confirmed != true || !context.mounted) return;
    final failure = await ref.read(homeControllerProvider.notifier).revoke(id);
    if (!context.mounted || failure == null) return;
    ScaffoldMessenger.of(context)
        .showSnackBar(SnackBar(content: Text(relayFailureText(failure))));
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final icon = platform == 'ios' ? Icons.phone_iphone : Icons.phone_android;
    return Card(
      child: ListTile(
        leading: Icon(icon),
        title: Text(label),
        subtitle: Row(
          children: [
            if (current) ...[
              Icon(
                Icons.check_circle,
                size: RelaySpacing.lg,
                color: Theme.of(context).colorScheme.primary,
              ),
              const SizedBox(width: RelaySpacing.xs),
            ],
            Flexible(child: Text(current ? 'This device' : platform)),
          ],
        ),
        trailing: current
            ? null
            : TextButton(
                onPressed: () => _revoke(context, ref),
                child: const Text('Revoke'),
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
    final state = ref.watch(lookupControllerProvider);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text('Look up a user', style: Theme.of(context).textTheme.titleMedium),
        const SizedBox(height: RelaySpacing.sm),
        Row(
          children: [
            Expanded(
              child: RelayTextField(
                label: 'Handle',
                controller: _handle,
                textInputAction: TextInputAction.search,
                enabled: !state.busy,
                onSubmitted: (_) => _lookup(),
              ),
            ),
            const SizedBox(width: RelaySpacing.sm),
            IconButton.filled(
              tooltip: 'Look up',
              onPressed: state.busy ? null : _lookup,
              icon: const Icon(Icons.search),
            ),
          ],
        ),
        const SizedBox(height: RelaySpacing.sm),
        if (state.busy)
          const RelayLoadingView(label: 'Looking up')
        else if (state.notFound)
          const RelayEmptyView(
            icon: Icons.inbox_outlined,
            title: 'No user matches that handle.',
          )
        else if (state.failure != null)
          RelayBanner(
            message: relayFailureText(state.failure!),
            kind: RelayBannerKind.error,
          )
        else if (state.result != null)
          Card(
            child: ListTile(
              leading: const Icon(Icons.person),
              title: Text('@${state.result!.handle}'),
              subtitle: SelectableText(state.result!.userId),
            ),
          ),
      ],
    );
  }
}
