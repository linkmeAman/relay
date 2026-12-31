import 'package:material_ui/material_ui.dart';

import '../../../../core/ui/tokens/relay_semantic_colors.dart';
import '../../../../core/ui/tokens/relay_size.dart';

/// A coloured or clear area that is one button, with a ring when the keyboard
/// stands on it.
class CampfireTapArea extends StatefulWidget {
  const CampfireTapArea({
    super.key,
    required this.onTap,
    required this.radius,
    required this.child,
    this.color,
  });

  /// Null when it can't be used now.
  final VoidCallback? onTap;
  final double radius;
  final Color? color;
  final Widget child;

  @override
  State<CampfireTapArea> createState() => _CampfireTapAreaState();
}

class _CampfireTapAreaState extends State<CampfireTapArea> {
  bool _focused = false;

  @override
  Widget build(BuildContext context) {
    final radius = BorderRadius.circular(widget.radius);
    return MergeSemantics(
      child: Semantics(
        button: true,
        enabled: widget.onTap != null,
        child: DecoratedBox(
          position: DecorationPosition.foreground,
          decoration: BoxDecoration(
            borderRadius: radius,
            border: _focused
                ? Border.all(
                    color: RelaySemanticColors.of(context).focusRing,
                    width: 2,
                  )
                : null,
          ),
          child: Material(
            type: widget.color == null
                ? MaterialType.transparency
                : MaterialType.canvas,
            color: widget.color,
            borderRadius: radius,
            child: InkWell(
              borderRadius: radius,
              onTap: widget.onTap,
              onFocusChange: (focused) => setState(() => _focused = focused),
              child: ConstrainedBox(
                constraints: const BoxConstraints(
                  minHeight: RelaySize.touch,
                  minWidth: RelaySize.touch,
                ),
                child: widget.child,
              ),
            ),
          ),
        ),
      ),
    );
  }
}
