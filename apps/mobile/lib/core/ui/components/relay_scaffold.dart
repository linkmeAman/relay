import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../tokens/relay_layout.dart';
import '../tokens/relay_size.dart';
import '../tokens/relay_spacing.dart';
import 'relay_app_bar.dart';
import 'relay_bottom_inset.dart';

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
/// low page it takes less, so the focused field still fits, and without room
/// for a button it is not there until the keyboard closes. On very low pages
/// without a keyboard, the bar follows the form in its scroll area. With [scroll]
/// false the child owns the layout (for lists that scroll themselves).
class RelayScaffold extends StatefulWidget {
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
    this.scrollBehindBottom = false,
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

  /// Lets scrolling content extend behind the enclosing bottom bar, with room
  /// to scroll clear of it. A page with its own [bottomBar] stays above it.
  final bool scrollBehindBottom;

  @override
  State<RelayScaffold> createState() => _RelayScaffoldState();
}

class _RelayScaffoldState extends State<RelayScaffold> {
  final _barKey = GlobalKey();

  double get _maxWidth => switch (widget.width) {
    RelayContentWidth.form => RelayLayout.formWidth,
    RelayContentWidth.list => RelayLayout.listWidth,
  };

  double get _gutter => switch (widget.width) {
    RelayContentWidth.form => RelaySpacing.xl,
    RelayContentWidth.list => RelaySpacing.lg,
  };

  static const double _barTop = RelaySpacing.sm;
  static const double _barBottom = RelaySpacing.lg;

  /// The lowest [bottomBar] that shows a whole touch target (UID-008).
  static const double _minBarHeight = _barTop + RelaySize.touch + _barBottom;

  /// The tallest [bottomBar] on a page of [height]: half of it. With the
  /// keyboard open it leaves one field its room: always the field itself and a
  /// line of text around the caret, and the error row under it as long as the
  /// bar still shows a touch target. When even that does not fit, it is 0: the
  /// form gets the room, and no strip of a button is left to tap.
  double _maxBarHeight(BuildContext context, double height) {
    final half = height / 2;
    if (MediaQuery.viewInsetsOf(context).bottom == 0) return half;
    final text = MediaQuery.textScalerOf(context);
    final line = text.scale(RelaySpacing.xl);
    final error = RelaySpacing.xs + text.scale(RelaySize.fieldErrorText);
    final overField = height - RelaySize.field - line;
    // The field's own line of text grows with the scale, too.
    final overError = overField + RelaySpacing.xl - error;
    final bar = math.min(
      half,
      math.min(overField, math.max(overError, _minBarHeight)),
    );
    return bar < _minBarHeight ? 0 : bar;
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
    final title = widget.title;
    final bottomBar = widget.bottomBar;
    final topBanner = widget.topBanner;
    final behindBottom =
        widget.scrollBehindBottom &&
        bottomBar == null &&
        relayBottomInset(context) > 0;
    return Scaffold(
      appBar: widget.showAppBar
          ? RelayAppBar(
              title: title == null ? null : Text(title),
              leading: widget.leading,
              actions: widget.actions,
            )
          : null,
      floatingActionButton: widget.floatingActionButton,
      bottomNavigationBar: widget.bottomNavigationBar,
      body: SafeArea(
        bottom: !behindBottom,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            ?topBanner,
            Expanded(
              child: LayoutBuilder(
                builder: (_, constraints) {
                  final inline =
                      bottomBar != null &&
                      widget.scroll &&
                      MediaQuery.viewInsetsOf(context).bottom == 0 &&
                      constraints.maxHeight / 2 < _minBarHeight;
                  final bar = bottomBar == null
                      ? null
                      : FocusTraversalGroup(
                          key: _barKey,
                          child: _column(bottomBar),
                        );
                  final padding = EdgeInsets.fromLTRB(
                    _gutter,
                    _barTop,
                    _gutter,
                    _barBottom,
                  );
                  final Widget content = widget.scroll
                      ? SingleChildScrollView(
                          keyboardDismissBehavior:
                              ScrollViewKeyboardDismissBehavior.onDrag,
                          padding: behindBottom
                              ? EdgeInsets.only(
                                  bottom: relayBottomScrollPadding(context),
                                )
                              : null,
                          child: Column(
                            mainAxisSize: MainAxisSize.min,
                            crossAxisAlignment: CrossAxisAlignment.stretch,
                            children: [
                              Padding(
                                padding: EdgeInsets.symmetric(
                                  horizontal: _gutter,
                                  vertical: RelaySpacing.lg,
                                ),
                                child: _column(widget.child),
                              ),
                              if (inline) Padding(padding: padding, child: bar),
                            ],
                          ),
                        )
                      : widget.child;
                  if (bottomBar == null) return content;
                  // The outer context: Scaffold hides the keyboard inset from
                  // its body.
                  final barHeight = _maxBarHeight(
                    context,
                    constraints.maxHeight,
                  );
                  // Without room it stays in the tree, to keep its state.
                  final outOfReach = barHeight == 0;
                  // Focus moves by position, and what is scrolled out of view
                  // in one area lies behind the other: keep the two apart
                  // (UID-010).
                  return Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      Expanded(child: FocusTraversalGroup(child: content)),
                      // Keep the form reachable while a tall footer scrolls.
                      if (!inline)
                        ConstrainedBox(
                          constraints: BoxConstraints(maxHeight: barHeight),
                          child: ExcludeFocus(
                            excluding: outOfReach,
                            child: ExcludeSemantics(
                              excluding: outOfReach,
                              child: SingleChildScrollView(
                                padding: padding,
                                child: bar,
                              ),
                            ),
                          ),
                        ),
                    ],
                  );
                },
              ),
            ),
          ],
        ),
      ),
    );
  }
}
