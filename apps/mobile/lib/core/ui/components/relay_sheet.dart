import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../tokens/relay_spacing.dart';

/// Modal bottom sheet of `design/11` §4: `surfaceContainerHigh`, `lg` top
/// radius and drag handle (from the theme), a headlineSmall title and `xl`
/// padding. It moves up with the keyboard. Closing by a drag can't be held back
/// with a [PopScope], so a sheet that must stay open while it works is not
/// [draggable].
abstract final class RelaySheet {
  static Future<T?> show<T>(
    BuildContext context, {
    required String title,
    required Widget child,
    bool scrollControlled = true,
    bool draggable = true,
  }) {
    return showModalBottomSheet<T>(
      context: context,
      isScrollControlled: scrollControlled,
      enableDrag: draggable,
      showDragHandle: draggable,
      useSafeArea: true,
      builder: (context) => Padding(
        // In place of the handle.
        padding: EdgeInsets.only(top: draggable ? 0 : RelaySpacing.xl),
        child: RelaySheetBody(title: title, child: child),
      ),
    );
  }
}

/// The content of a [RelaySheet]: title, then [child], padded by `xl` and by
/// the keyboard inset.
class RelaySheetBody extends StatelessWidget {
  const RelaySheetBody({super.key, required this.title, required this.child});

  final String title;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final insets = MediaQuery.viewInsetsOf(context);
    final bottom = MediaQuery.viewPaddingOf(context).bottom;
    // The scrolling area ends above the system bar or the keyboard, so that
    // nothing scrolled into view stays behind them.
    final clearance = math.max(insets.bottom, bottom);
    return Padding(
      padding: EdgeInsets.only(bottom: clearance),
      child: SingleChildScrollView(
        padding: const EdgeInsets.fromLTRB(
          RelaySpacing.xl,
          0,
          RelaySpacing.xl,
          RelaySpacing.xl,
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            Semantics(
              header: true,
              child: Text(
                title,
                style: Theme.of(context).textTheme.headlineSmall,
              ),
            ),
            const SizedBox(height: RelaySpacing.lg),
            child,
          ],
        ),
      ),
    );
  }
}
