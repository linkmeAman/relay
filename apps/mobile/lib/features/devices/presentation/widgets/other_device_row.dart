import 'package:material_ui/material_ui.dart';

import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../../../core/ui/tokens/relay_typography.dart';

/// Another device's row. Its "Sign out" sits beside the text, or below it when
/// [stacked], so that the last use is always readable (UID-011).
class OtherDeviceRow extends StatelessWidget {
  const OtherDeviceRow({
    super.key,
    required this.icon,
    required this.label,
    required this.subtitle,
    required this.signOutLabel,
    required this.stacked,
    required this.revoking,
    required this.onSignOut,
  });

  final IconData icon;
  final String label;
  final String? subtitle;
  final String signOutLabel;
  final bool stacked;
  final bool revoking;
  final VoidCallback? onSignOut;

  /// Where the text of a row starts: its padding, the icon tile and the gap.
  static const double _textStart =
      RelaySpacing.lg + RelaySize.settingsIconTile + RelaySpacing.lg;

  /// Whether a row of [width] shows each of its texts on one line with
  /// "Sign out" beside them. The screen asks for all rows, so that they agree.
  static bool fits(
    BuildContext context, {
    required double width,
    required String label,
    required String? subtitle,
    required String signOutLabel,
  }) {
    final textTheme = Theme.of(context).textTheme;
    double textWidth(String text, TextStyle? style) {
      final painter = TextPainter(
        text: TextSpan(text: text, style: style),
        textDirection: Directionality.of(context),
        textScaler: MediaQuery.textScalerOf(context),
      )..layout();
      final width = painter.width;
      painter.dispose();
      return width;
    }

    final button =
        textWidth(signOutLabel, RelayTypography.labelLarge) +
        RelaySpacing.xl * 2;
    final room =
        width - _textStart - RelaySpacing.sm - button - RelaySpacing.lg;
    return textWidth(label, textTheme.bodyLarge) <= room &&
        textWidth(subtitle ?? '', textTheme.bodyMedium) <= room;
  }

  @override
  Widget build(BuildContext context) {
    final button = RelayButton(
      label: signOutLabel,
      variant: RelayButtonVariant.outlined,
      loading: revoking,
      onPressed: onSignOut,
    );
    final row = RelaySettingsRow(
      icon: icon,
      title: label,
      subtitle: subtitle,
      trailing: stacked ? null : button,
    );
    if (!stacked) return row;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        row,
        Padding(
          padding: const EdgeInsetsDirectional.only(
            start: _textStart,
            end: RelaySpacing.lg,
            bottom: RelaySpacing.lg,
          ),
          child: button,
        ),
      ],
    );
  }
}
