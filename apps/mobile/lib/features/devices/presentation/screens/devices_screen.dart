import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_dialog.dart';
import '../../../../core/ui/components/relay_error_view.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/components/relay_step_header.dart';
import '../../../../core/ui/feedback/relay_haptics.dart';
import '../../../../core/ui/formatting/relay_timestamp_label.dart';
import '../../../../core/ui/motion/relay_motion.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/devices_controller.dart';

/// Where the account is signed in (`design/15` §2, UID-025): this device,
/// then the others, each of which can be signed out after a confirmation.
/// This device has no sign-out here; that lives on You.
class DevicesScreen extends ConsumerWidget {
  const DevicesScreen({super.key, this.topBanner});

  final Widget? topBanner;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final devices = ref.watch(devicesControllerProvider);
    return RelayScaffold(
      topBanner: topBanner,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          RelayStepHeader(
            title: l10n.devicesTitle,
            body: devices.whenOrNull(
              data: (items) => l10n.devicesBody(items.length),
            ),
          ),
          const SizedBox(height: RelaySpacing.lg),
          devices.when(
            loading: () => RelayLoadingView(label: l10n.devicesLoading),
            error: (error, stackTrace) => RelayErrorView(
              message: relayFailureText(
                l10n,
                error is RelayFailure
                    ? error
                    : const RelayFailure(RelayErrorCode.internal),
              ),
              onRetry: relayFailureRetryable(error)
                  ? () => ref.invalidate(devicesControllerProvider)
                  : null,
            ),
            data: (items) {
              final all = items.map(
                (device) => _DeviceItem(
                  id: device.id,
                  label: device.label,
                  ios: device.platform == 'ios',
                  current: device.current,
                  lastActive: device.lastSeenAt ?? device.createdAt,
                ),
              );
              final current = [
                for (final device in all)
                  if (device.current) device,
              ];
              final others = [
                for (final device in all)
                  if (!device.current) device,
              ];
              return Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  if (current.isNotEmpty)
                    RelaySection(
                      title: l10n.devicesThisSection,
                      children: [
                        for (final device in current)
                          RelaySettingsRow(
                            icon: device.icon,
                            title: device.label,
                            subtitle: l10n.devicesActiveNow,
                          ),
                      ],
                    ),
                  _OtherDevices(devices: others),
                ],
              );
            },
          ),
        ],
      ),
    );
  }
}

/// What a device row shows, mapped from the controller's devices so the
/// screen never names the data model (UIA-003).
@immutable
class _DeviceItem {
  const _DeviceItem({
    required this.id,
    required this.label,
    required this.ios,
    required this.current,
    required this.lastActive,
  });

  final String id;
  final String label;
  final bool ios;
  final bool current;
  final DateTime? lastActive;

  IconData get icon =>
      ios ? Icons.phone_iphone_rounded : Icons.phone_android_rounded;
}

/// The "Other devices" section. It keeps a signed-out row on screen long
/// enough to animate it out (`short`, instant under reduced motion), and owns
/// the revoke flow so its snackbar outlives the row.
class _OtherDevices extends ConsumerStatefulWidget {
  const _OtherDevices({required this.devices});

  final List<_DeviceItem> devices;

  @override
  ConsumerState<_OtherDevices> createState() => _OtherDevicesState();
}

class _OtherDevicesState extends ConsumerState<_OtherDevices> {
  late List<_DeviceItem> _shown = widget.devices;
  final Set<String> _leaving = {};
  final Set<String> _revoking = {};

  @override
  void didUpdateWidget(_OtherDevices oldWidget) {
    super.didUpdateWidget(oldWidget);
    final ids = {for (final device in widget.devices) device.id};
    final merged = [...widget.devices];
    for (var i = 0; i < _shown.length; i++) {
      final device = _shown[i];
      if (ids.contains(device.id)) continue;
      _leaving.add(device.id);
      merged.insert(i < merged.length ? i : merged.length, device);
    }
    _shown = merged;
  }

  void _removed(String id) {
    if (!mounted) return;
    setState(() {
      _leaving.remove(id);
      _shown = [
        for (final device in _shown)
          if (device.id != id) device,
      ];
    });
  }

  Future<void> _revoke(_DeviceItem device) async {
    if (_revoking.contains(device.id) || _leaving.contains(device.id)) return;
    final l10n = AppLocalizations.of(context);
    final confirmed = await RelayDialog.confirm(
      context,
      title: l10n.revokeDeviceTitle(device.label),
      body: l10n.revokeDeviceBody,
      confirmLabel: l10n.actionSignOut,
      cancelLabel: l10n.actionCancel,
      destructive: true,
    );
    if (!confirmed || !mounted) return;
    setState(() => _revoking.add(device.id));
    try {
      final failure = await ref
          .read(devicesControllerProvider.notifier)
          .revoke(device.id);
      if (!mounted) return;
      if (failure != null) RelayHaptics.error();
      RelaySnackbar.show(
        context,
        message: failure == null
            ? l10n.devicesRevoked(device.label)
            : relayFailureText(l10n, failure),
      );
    } finally {
      if (mounted) setState(() => _revoking.remove(device.id));
    }
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final locale = Localizations.localeOf(context);
    return RelaySection(
      title: l10n.devicesOtherSection,
      children: [
        if (_shown.isEmpty)
          Padding(
            padding: const EdgeInsets.all(RelaySpacing.lg),
            child: Text(
              l10n.devicesOnlyThis,
              style: Theme.of(context).textTheme.bodyMedium?.copyWith(
                color: Theme.of(context).colorScheme.onSurfaceVariant,
              ),
            ),
          ),
        for (final device in _shown)
          _CollapseOut(
            key: ValueKey(device.id),
            leaving: _leaving.contains(device.id),
            onDone: () => _removed(device.id),
            child: _OtherDeviceRow(
              device: device,
              subtitle: switch (device.lastActive) {
                final at? => l10n.devicesLastSeen(
                  relayTimestampLabel(
                    at,
                    locale: locale,
                    use24HourFormat: MediaQuery.alwaysUse24HourFormatOf(
                      context,
                    ),
                    yesterdayLabel: l10n.uiYesterday,
                  ),
                ),
                null => null,
              },
              signOutLabel: l10n.actionSignOut,
              revoking: _revoking.contains(device.id),
              onSignOut:
                  _revoking.contains(device.id) || _leaving.contains(device.id)
                  ? null
                  : () => _revoke(device),
            ),
          ),
      ],
    );
  }
}

/// Another device's row. Its "Sign out" sits on the right, or under the text
/// when large text would squeeze the label (UID-011), like `RelayBanner`.
class _OtherDeviceRow extends StatelessWidget {
  const _OtherDeviceRow({
    required this.device,
    required this.subtitle,
    required this.signOutLabel,
    required this.revoking,
    required this.onSignOut,
  });

  final _DeviceItem device;
  final String? subtitle;
  final String signOutLabel;
  final bool revoking;
  final VoidCallback? onSignOut;

  @override
  Widget build(BuildContext context) {
    final button = _DestructiveTextButton(
      label: signOutLabel,
      loading: revoking,
      onPressed: onSignOut,
    );
    final stacked = MediaQuery.textScalerOf(context).scale(1) > 1.5;
    final row = RelaySettingsRow(
      icon: device.icon,
      title: device.label,
      subtitle: subtitle,
      trailing: stacked ? null : button,
    );
    if (!stacked) return row;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        row,
        Align(
          alignment: AlignmentDirectional.centerEnd,
          child: Padding(
            padding: const EdgeInsetsDirectional.only(
              end: RelaySpacing.sm,
              bottom: RelaySpacing.sm,
            ),
            child: button,
          ),
        ),
      ],
    );
  }
}

/// `RelayButton.text` in the theme's `error` color, the way
/// [RelayDialog.confirm] draws its destructive action (`design/15` §2).
class _DestructiveTextButton extends StatelessWidget {
  const _DestructiveTextButton({
    required this.label,
    this.loading = false,
    required this.onPressed,
  });

  final String label;
  final bool loading;
  final VoidCallback? onPressed;

  @override
  Widget build(BuildContext context) {
    return TextButtonTheme(
      data: TextButtonThemeData(
        style: TextButton.styleFrom(
          foregroundColor: Theme.of(context).colorScheme.error,
        ).merge(TextButtonTheme.of(context).style),
      ),
      child: RelayButton(
        label: label,
        variant: RelayButtonVariant.text,
        loading: loading,
        onPressed: onPressed,
      ),
    );
  }
}

/// Shrinks and fades its [child] away once [leaving] turns true, then calls
/// [onDone]. Under reduced motion it is removed at once (UID-012).
class _CollapseOut extends StatefulWidget {
  const _CollapseOut({
    super.key,
    required this.leaving,
    required this.onDone,
    required this.child,
  });

  final bool leaving;
  final VoidCallback onDone;
  final Widget child;

  @override
  State<_CollapseOut> createState() => _CollapseOutState();
}

class _CollapseOutState extends State<_CollapseOut>
    with SingleTickerProviderStateMixin {
  late final AnimationController _controller = AnimationController(
    vsync: this,
    value: 1,
  );
  late final Animation<double> _curve = CurvedAnimation(
    parent: _controller,
    curve: RelayMotion.exit,
  );

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _controller.duration = RelayMotion.of(context, RelayMotion.short);
  }

  @override
  void didUpdateWidget(_CollapseOut oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.leaving && !oldWidget.leaving) {
      _controller.reverse().whenComplete(widget.onDone);
    }
  }

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return IgnorePointer(
      ignoring: widget.leaving,
      child: ExcludeSemantics(
        excluding: widget.leaving,
        child: SizeTransition(
          sizeFactor: _curve,
          alignment: AlignmentDirectional.topStart,
          child: FadeTransition(opacity: _curve, child: widget.child),
        ),
      ),
    );
  }
}
