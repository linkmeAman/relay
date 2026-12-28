import 'package:material_ui/material_ui.dart';

/// Has a screen reader say something by itself once: when [news] is new and
/// its page is in sight. Android has given up announcements, so [builder] makes
/// a live region while its second argument is true. That ends with the next
/// [read] and when another page covers this one, since a live region that comes
/// back is said again. What came while another page was on top was told there.
class SaysOnce extends StatefulWidget {
  const SaysOnce({
    super.key,
    required this.news,
    required this.read,
    required this.builder,
    this.knownAtFirst = false,
  });

  /// What is told, such as the ID of an introduction; null for nothing.
  final Object? news;

  /// The answer of the server that it comes from.
  final Object read;
  final Widget Function(BuildContext context, bool spoken) builder;

  /// Whether news that is there with the first build was told by another page.
  final bool knownAtFirst;

  @override
  State<SaysOnce> createState() => _SaysOnceState();
}

class _SaysOnceState extends State<SaysOnce> {
  Object? _said;
  Object? _read;
  bool _spoken = false;

  /// Whether the page was in sight at the last build.
  late bool _wasInSight = !widget.knownAtFirst;

  @override
  Widget build(BuildContext context) {
    final inSight =
        TickerMode.valuesOf(context).enabled &&
        (ModalRoute.isCurrentOf(context) ?? true);
    if (widget.news case final news? when news != _said) {
      _said = news;
      _spoken = inSight && _wasInSight;
    } else if (!inSight || !identical(widget.read, _read)) {
      _spoken = false;
    }
    _read = widget.read;
    _wasInSight = inSight;
    return widget.builder(context, _spoken);
  }
}
