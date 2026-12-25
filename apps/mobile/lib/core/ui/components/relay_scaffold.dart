import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../tokens/relay_layout.dart';
import '../tokens/relay_size.dart';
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
/// hero action, lifted above the keyboard with `lg` padding. The bar takes at
/// most half the page and scrolls inside itself; over the keyboard on a very
/// low page it takes less, so the focused field still fits. With [scroll]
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

  /// The tallest [bottomBar] on a page of [height]: half of it, and with the
  /// keyboard open no more than one field leaves over. A field needs its own
  /// height and one line of text, which Flutter keeps free around the caret.
  double _maxBarHeight(BuildContext context, double height) {
    final half = height / 2;
    if (MediaQuery.viewInsetsOf(context).bottom == 0) return half;
    final line = MediaQuery.textScalerOf(context).scale(RelaySpacing.xl);
    return math.max(0, math.min(half, height - RelaySize.field - line));
  }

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
                builder: (_, constraints) => Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    Expanded(child: content),
                    if (bottomBar != null)
                      ConstrainedBox(
                        constraints: BoxConstraints(
                          // Keep the form reachable while a tall footer scrolls.
                          // The outer context: Scaffold hides the keyboard
                          // inset from its body.
                          maxHeight: _maxBarHeight(
                            context,
                            constraints.maxHeight,
                          ),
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
