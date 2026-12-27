import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../app/app_version.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_mark.dart';
import '../../../../core/ui/components/relay_hero.dart';
import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';

/// The open-source licenses (`design/15` §3): Flutter's [LicensePage] with
/// the Relay name, the mark on the colours of the You area, and the version. The bundled Inter and Sora OFL texts
/// are listed because `main.dart` registers them with `LicenseRegistry`.
class LicensesScreen extends StatefulWidget {
  const LicensesScreen({super.key, this.topBanner, this.showTopBanner});

  /// The mark size `design/15` §3 names for the license page header.
  static const double markSize = 48;

  final Widget? topBanner;
  final ValueListenable<bool>? showTopBanner;

  @override
  State<LicensesScreen> createState() => _LicensesScreenState();
}

class _LicensesScreenState extends State<LicensesScreen> {
  final GlobalKey<ScaffoldMessengerState> _messengerKey =
      GlobalKey<ScaffoldMessengerState>();
  bool _bannerShown = false;

  bool get _shouldShow =>
      widget.topBanner != null && (widget.showTopBanner?.value ?? true);

  @override
  void initState() {
    super.initState();
    widget.showTopBanner?.addListener(_syncBanner);
    WidgetsBinding.instance.addPostFrameCallback((_) => _syncBanner());
  }

  @override
  void didUpdateWidget(LicensesScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.showTopBanner != widget.showTopBanner) {
      oldWidget.showTopBanner?.removeListener(_syncBanner);
      widget.showTopBanner?.addListener(_syncBanner);
    }
    if (oldWidget.topBanner != widget.topBanner ||
        oldWidget.showTopBanner != widget.showTopBanner) {
      WidgetsBinding.instance.addPostFrameCallback((_) => _syncBanner());
    }
  }

  @override
  void dispose() {
    widget.showTopBanner?.removeListener(_syncBanner);
    super.dispose();
  }

  void _syncBanner() {
    if (!mounted) return;
    final messenger = _messengerKey.currentState;
    if (messenger == null) return;
    if (!_shouldShow) {
      if (_bannerShown) {
        messenger.removeCurrentMaterialBanner();
        _bannerShown = false;
      }
      return;
    }
    final banner = widget.topBanner;
    if (banner == null || _bannerShown) return;
    final theme = Theme.of(context);
    messenger.removeCurrentMaterialBanner();
    messenger.showMaterialBanner(
      MaterialBanner(
        content: banner,
        actions: const [SizedBox.shrink()],
        elevation: 0,
        minActionBarHeight: 0,
        forceActionsBelow: true,
        padding: const EdgeInsets.only(bottom: RelaySpacing.sm),
        margin: EdgeInsets.zero,
        backgroundColor: theme.scaffoldBackgroundColor,
        dividerColor: theme.scaffoldBackgroundColor,
      ),
    );
    _bannerShown = true;
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final colors = RelaySemanticColors.of(context).areaYou;
    return ScaffoldMessenger(
      key: _messengerKey,
      child: LicensePage(
        applicationName: l10n.appTitle,
        applicationVersion: appVersion,
        applicationIcon: Padding(
          padding: const EdgeInsets.symmetric(vertical: RelaySpacing.md),
          child: RelayHero(
            colors: colors,
            child: RelayMark(size: LicensesScreen.markSize, color: colors.on),
          ),
        ),
      ),
    );
  }
}
