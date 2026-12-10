import 'package:material_ui/material_ui.dart';

import '../tokens/relay_layout.dart';
import '../tokens/relay_spacing.dart';
import 'relay_app_bar.dart';

/// How wide a screen's content column may grow (`design/10` §4).
enum RelayContentWidth {
  /// Auth and You screens: 440 dp with `xl` gutters.
  form,

  /// Chat lists and conversations: 640 dp with `lg` gutters.
  list,
}

/// Shared page shell (`design/11` §4): a [RelayAppBar], an optional banner
/// under it, safe areas, keyboard-aware scrolling, the content centred at its
/// [width] with its gutter, and an optional pinned [bottomBar] for the screen's
/// hero action, lifted above the keyboard with `lg` padding. With [scroll]
/// false the child owns the layout (for lists that scroll themselves).
class RelayScaffold extends StatelessWidget {
  const RelayScaffold({
    super.key,
    this.title,
    required this.child,
    this.actions,
    this.floatingActionButton,
    this.bottomBar,
    @Deprecated('v2: use bottomBar; the bottom NavigationBar goes in P2')
    this.bottomNavigationBar,
    this.scroll = true,
    this.showAppBar = true,
    this.width = RelayContentWidth.form,
    this.leading,
    this.topBanner,
  });

  final String? title;
  final Widget child;
  final List<Widget>? actions;
  final Widget? floatingActionButton;

  /// Pinned bottom area, e.g. the auth screens' primary button.
  final Widget? bottomBar;
  final Widget? bottomNavigationBar;
  final bool scroll;

  /// False when the screen provides its own header instead of an app bar.
  final bool showAppBar;
  final RelayContentWidth width;
  final Widget? leading;

  /// Sits under the app bar, e.g. the connection banner.
  final Widget? topBanner;

  double get _maxWidth => switch (width) {
    RelayContentWidth.form => RelayLayout.formWidth,
    RelayContentWidth.list => RelayLayout.listWidth,
  };

  double get _gutter => switch (width) {
    RelayContentWidth.form => RelaySpacing.xl,
    RelayContentWidth.list => RelaySpacing.lg,
  };

  Widget _column(Widget content) {
    return Center(
      child: ConstrainedBox(
        constraints: BoxConstraints(maxWidth: _maxWidth),
        child: content,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final title = this.title;
    final Widget content = scroll
        ? SingleChildScrollView(
            keyboardDismissBehavior: ScrollViewKeyboardDismissBehavior.onDrag,
            padding: EdgeInsets.symmetric(
              horizontal: _gutter,
              vertical: RelaySpacing.lg,
            ),
            child: _column(child),
          )
        : child;
    final bottomBar = this.bottomBar;
    final topBanner = this.topBanner;
    return Scaffold(
      appBar: showAppBar
          ? RelayAppBar(
              title: title == null ? null : Text(title),
              leading: leading,
              actions: actions,
            )
          : null,
      floatingActionButton: floatingActionButton,
      bottomNavigationBar: bottomNavigationBar,
      body: SafeArea(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            ?topBanner,
            Expanded(
              child: LayoutBuilder(
                builder: (context, constraints) => Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    Expanded(child: content),
                    if (bottomBar != null)
                      ConstrainedBox(
                        constraints: BoxConstraints(
                          // Keep the form reachable while a tall footer scrolls.
                          maxHeight: constraints.maxHeight / 2,
                        ),
                        child: SingleChildScrollView(
                          padding: EdgeInsets.fromLTRB(
                            _gutter,
                            RelaySpacing.sm,
                            _gutter,
                            RelaySpacing.lg,
                          ),
                          child: _column(bottomBar),
                        ),
                      ),
                  ],
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
