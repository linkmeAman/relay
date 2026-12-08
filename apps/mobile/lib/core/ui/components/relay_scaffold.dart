import 'package:material_ui/material_ui.dart';

import '../tokens/relay_layout.dart';
import '../tokens/relay_spacing.dart';

/// Shared page shell: app bar, safe area, keyboard-aware scrolling and a
/// centred content column on wide screens. With [scroll] false the child owns
/// the layout (for lists that scroll themselves).
class RelayScaffold extends StatelessWidget {
  const RelayScaffold({
    super.key,
    required this.title,
    required this.child,
    this.actions,
    this.floatingActionButton,
    this.bottomNavigationBar,
    this.scroll = true,
    this.showAppBar = true,
  });

  final String title;
  final Widget child;
  final List<Widget>? actions;
  final Widget? floatingActionButton;
  final Widget? bottomNavigationBar;
  final bool scroll;

  /// False when the screen provides its own header instead of an app bar.
  final bool showAppBar;

  @override
  Widget build(BuildContext context) {
    final body = scroll
        ? SingleChildScrollView(
            keyboardDismissBehavior: ScrollViewKeyboardDismissBehavior.onDrag,
            padding: const EdgeInsets.all(RelaySpacing.lg),
            child: Center(
              child: ConstrainedBox(
                constraints: const BoxConstraints(
                  maxWidth: RelayLayout.maxContentWidth,
                ),
                child: child,
              ),
            ),
          )
        : child;
    return Scaffold(
      appBar: showAppBar ? AppBar(title: Text(title), actions: actions) : null,
      floatingActionButton: floatingActionButton,
      bottomNavigationBar: bottomNavigationBar,
      body: SafeArea(child: body),
    );
  }
}
