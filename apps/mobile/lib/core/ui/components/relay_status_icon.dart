import 'package:material_ui/material_ui.dart';

import '../motion/relay_motion.dart';
import '../tokens/relay_size.dart';

/// Delivery status of an outgoing message (UID-019).
enum RelayMessageStatus { pending, sent, delivered, read, failed }

/// The status tick of an outgoing message (`design/11` §3, UID-019).
///
/// Shapes, not colors, tell the states apart (UID-013): a clock for pending,
/// one check for sent, two checks for delivered, two checks inside a filled
/// circle for read, and an error mark for failed. A change fades the new glyph
/// in over `short` (instant under reduced motion); only one glyph is ever in
/// the tree, so the old tick never lingers. [semanticsLabel] is the localized
/// status (UID-009).
class RelayStatusIcon extends StatefulWidget {
  const RelayStatusIcon({
    super.key,
    required this.status,
    required this.semanticsLabel,
    required this.color,
    this.size = RelaySize.iconStatus,
  });

  final RelayMessageStatus status;
  final String semanticsLabel;
  final Color color;
  final double size;

  static IconData iconOf(RelayMessageStatus status) => switch (status) {
    RelayMessageStatus.pending => Icons.schedule_rounded,
    RelayMessageStatus.sent => Icons.check_rounded,
    RelayMessageStatus.delivered => Icons.done_all_rounded,
    RelayMessageStatus.read => Icons.done_all_rounded,
    RelayMessageStatus.failed => Icons.error_rounded,
  };

  @override
  State<RelayStatusIcon> createState() => _RelayStatusIconState();
}

class _RelayStatusIconState extends State<RelayStatusIcon>
    with SingleTickerProviderStateMixin {
  late final AnimationController _fade = AnimationController(
    vsync: this,
    duration: RelayMotion.short,
    value: 1,
  );

  @override
  void didUpdateWidget(RelayStatusIcon oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.status == widget.status) return;
    if (RelayMotion.reduced(context)) {
      _fade.value = 1;
    } else {
      _fade.forward(from: 0);
    }
  }

  @override
  void dispose() {
    _fade.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final size = widget.size;
    final color = widget.color;
    final read = widget.status == RelayMessageStatus.read;
    Widget glyph = Icon(
      RelayStatusIcon.iconOf(widget.status),
      size: read ? size * 0.75 : size,
      color: read ? _onFill(color) : color,
      fill: read ? 1 : 0,
    );
    if (read) {
      glyph = Container(
        key: const ValueKey('relay-status-read-fill'),
        width: size,
        height: size,
        alignment: Alignment.center,
        decoration: BoxDecoration(color: color, shape: BoxShape.circle),
        child: glyph,
      );
    }
    return Semantics(
      label: widget.semanticsLabel,
      excludeSemantics: true,
      child: SizedBox.square(
        dimension: size,
        child: FadeTransition(opacity: _fade, child: glyph),
      ),
    );
  }

  /// The tick inside the read circle uses the opposite luminance.
  static Color _onFill(Color fill) {
    return ThemeData.estimateBrightnessForColor(fill) == Brightness.dark
        ? const Color(0xFFFFFFFF)
        : const Color(0xFF000000);
  }
}
