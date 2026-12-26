import 'package:material_ui/material_ui.dart';

/// Space occupied by an extended bottom bar beyond the system safe area.
double relayBottomInset(BuildContext context) =>
    (MediaQuery.paddingOf(context).bottom -
            MediaQuery.viewPaddingOf(context).bottom)
        .clamp(0.0, double.infinity);

/// Full clearance for content scrolling behind an extended bottom bar.
double relayBottomScrollPadding(BuildContext context) =>
    relayBottomInset(context) > 0 ? MediaQuery.paddingOf(context).bottom : 0;
