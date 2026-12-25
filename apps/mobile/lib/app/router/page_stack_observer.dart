import 'package:flutter/widgets.dart';

/// Knows which pages of the app's navigator lie over which, so that an open
/// chat can tell whether it is covered (`design/12` §4, `design/14` §3.2).
///
/// Sheets, dialogs and menus are never counted. A page counts until it has
/// really gone, which [TransitionRoute.completed] reports however it went:
/// closed, removed or replaced, with or without movement, and never for a
/// cancelled back gesture. A page may therefore count as covered a moment too
/// long, but never as uncovered too early.
///
/// Listeners are told while Flutter builds, so they must not change provider
/// state. The observer holds nothing to release, and routes may still go after
/// the router has: it is never disposed.
class PageStackObserver extends NavigatorObserver with ChangeNotifier {
  /// The page routes, bottom to top, with the ones that are still leaving.
  final List<Route<dynamic>> _pages = [];

  /// The navigator [_pages] belongs to.
  NavigatorState? _owner;

  /// Whether no other page lies over [page].
  bool isOnTop(Route<dynamic>? page) => identical(_pages.lastOrNull, page);

  @override
  void didPush(Route<dynamic> route, Route<dynamic>? previousRoute) =>
      _insert(route, previousRoute);

  /// The replaced page stays below the new one until it has gone.
  @override
  void didReplace({Route<dynamic>? newRoute, Route<dynamic>? oldRoute}) {
    if (newRoute != null) _insert(newRoute, oldRoute);
  }

  /// Puts [route] directly above [below], or on top when that is not a page.
  void _insert(Route<dynamic> route, Route<dynamic>? below) {
    if (!identical(_owner, navigator)) {
      // A new navigator: what the old one still reports finds nothing here.
      _owner = navigator;
      _pages.clear();
    }
    if (route is! PageRoute<dynamic> || _pages.contains(route)) return;
    final index = below == null ? -1 : _pages.indexOf(below);
    _pages.insert(index < 0 ? _pages.length : index + 1, route);
    route.completed.whenComplete(() {
      if (_pages.remove(route)) notifyListeners();
    });
    notifyListeners();
  }
}
