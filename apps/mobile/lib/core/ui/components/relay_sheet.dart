import 'package:material_ui/material_ui.dart';

import '../tokens/relay_spacing.dart';

/// Modal bottom sheet of `design/11` §4: `surfaceContainerHigh`, `lg` top
/// radius and drag handle (from the theme), a headlineSmall title and `xl`
/// padding. It moves up with the keyboard.
abstract final class RelaySheet {
  static Future<T?> show<T>(
    BuildContext context, {
    required String title,
    required Widget child,
    bool scrollControlled = true,
  }) {
    return showModalBottomSheet<T>(
      context: context,
      isScrollControlled: scrollControlled,
      showDragHandle: true,
      useSafeArea: true,
      builder: (context) => RelaySheetBody(title: title, child: child),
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
    return Padding(
      padding: EdgeInsets.only(bottom: insets.bottom),
      child: SingleChildScrollView(
        padding: EdgeInsets.fromLTRB(
          RelaySpacing.xl,
          0,
          RelaySpacing.xl,
          RelaySpacing.xl + (insets.bottom > 0 ? 0 : bottom),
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
