import 'package:material_ui/material_ui.dart';

/// Wraps a code field so the screen can focus it again after a wrong code
/// (`design/13` §4.4): `RelayCodeField` keeps its focus node private, so
/// this parent node finds the field among its descendants.
class CodeFocus extends StatelessWidget {
  const CodeFocus({super.key, required this.node, required this.child});

  final FocusNode node;
  final Widget child;

  /// Focuses the first focusable field under [node] after the next frame,
  /// once a disabled field is enabled again.
  static void refocus(FocusNode node) {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      for (final descendant in node.descendants) {
        if (descendant.canRequestFocus) {
          descendant.requestFocus();
          return;
        }
      }
    });
  }

  @override
  Widget build(BuildContext context) => Focus(
    focusNode: node,
    canRequestFocus: false,
    skipTraversal: true,
    child: child,
  );
}
