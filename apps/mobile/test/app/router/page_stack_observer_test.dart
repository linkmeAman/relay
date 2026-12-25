import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/app/router/page_stack_observer.dart';

const Duration _movement = Duration(milliseconds: 300);

PageRoute<void> _page(String name) => PageRouteBuilder<void>(
  settings: RouteSettings(name: name),
  transitionDuration: _movement,
  reverseTransitionDuration: _movement,
  pageBuilder: (_, _, _) => Text(name, textDirection: TextDirection.ltr),
);

/// A route that is no page, as sheets, dialogs and menus are.
Route<void> _popup() => RawDialogRoute<void>(
  pageBuilder: (_, _, _) =>
      const Text('popup', textDirection: TextDirection.ltr),
);

/// A navigator with the observer and one page, "chat".
class _Rig {
  _Rig(this.tester) {
    pages.addListener(() => reports.add(isCovered));
  }

  final WidgetTester tester;
  final PageStackObserver pages = PageStackObserver();
  final PageRoute<void> chat = _page('chat');

  /// Whether the chat was covered at each report.
  final List<bool> reports = [];

  bool get isCovered => !pages.isOnTop(chat);

  NavigatorState get navigator => tester.state(find.byType(Navigator));

  Future<void> start({Key? key, Route<void>? first}) => tester.pumpWidget(
    Directionality(
      textDirection: TextDirection.ltr,
      child: Navigator(
        key: key,
        observers: [pages],
        onGenerateRoute: (_) => first ?? chat,
      ),
    ),
  );

  void push(Route<void> route) => unawaited(navigator.push(route));
}

void main() {
  testWidgets('a page covers from the push until it has really gone', (
    tester,
  ) async {
    final rig = _Rig(tester);
    await rig.start();
    expect(rig.isCovered, isFalse);

    rig.push(_page('info'));
    // Before the first frame of the page.
    expect(rig.isCovered, isTrue);
    await tester.pumpAndSettle();

    rig.navigator.pop();
    await tester.pump();
    await tester.pump(_movement - const Duration(milliseconds: 10));
    expect(rig.isCovered, isTrue);
    await tester.pumpAndSettle();
    expect(rig.isCovered, isFalse);
    expect(rig.reports, [false, true, false]);
  });

  testWidgets('sheets, dialogs and menus do not count', (tester) async {
    final rig = _Rig(tester);
    await rig.start();
    rig.push(_popup());
    await tester.pumpAndSettle();
    expect(find.text('popup'), findsOneWidget);
    expect(rig.isCovered, isFalse);

    // A page over a sheet covers the chat below both.
    rig.push(_page('info'));
    await tester.pumpAndSettle();
    expect(rig.isCovered, isTrue);
    rig.navigator.pop();
    await tester.pumpAndSettle();
    expect(find.text('popup'), findsOneWidget);
    expect(rig.isCovered, isFalse);
  });

  testWidgets('a removed page counts until it has gone', (tester) async {
    final rig = _Rig(tester);
    final info = _page('info');
    await rig.start();
    rig.push(info);
    rig.push(_popup());
    await tester.pumpAndSettle();
    rig.navigator.removeRoute(info);
    await tester.pumpAndSettle();
    expect(find.text('popup'), findsOneWidget);
    expect(rig.isCovered, isFalse);
  });

  testWidgets('a replaced page stays until it has gone', (tester) async {
    final rig = _Rig(tester);
    final info = _page('info');
    final third = _page('third');
    await rig.start();
    rig.push(info);
    await tester.pumpAndSettle();
    rig.navigator.replace(oldRoute: info, newRoute: third);
    expect(rig.isCovered, isTrue);
    expect(rig.pages.isOnTop(third), isTrue);
    await tester.pumpAndSettle();
    expect(rig.isCovered, isTrue);
    rig.navigator.pop();
    await tester.pumpAndSettle();
    expect(rig.reports, [false, true, true, true, false]);
  });

  testWidgets('a page pushed while another closes is on top in the end', (
    tester,
  ) async {
    final rig = _Rig(tester);
    final other = _page('other chat');
    await rig.start();
    rig.push(_page('info'));
    await tester.pumpAndSettle();
    rig.navigator.pop();
    await tester.pump(const Duration(milliseconds: 100));
    rig.push(other);
    // The closing page still counts, for the new page too.
    expect(rig.pages.isOnTop(other), isFalse);
    await tester.pumpAndSettle();
    expect(rig.pages.isOnTop(other), isTrue);
    expect(rig.isCovered, isTrue);
  });

  testWidgets('late signals of an old navigator change nothing', (
    tester,
  ) async {
    final rig = _Rig(tester);
    await rig.start(key: const ValueKey('old'), first: _page('old chat'));
    rig.push(_page('old info'));
    await tester.pumpAndSettle();

    await tester.pumpWidget(const SizedBox());
    await rig.start(key: const ValueKey('new'));
    rig.push(_page('info'));
    await tester.pumpAndSettle();
    expect(rig.isCovered, isTrue);
    rig.navigator.pop();
    await tester.pumpAndSettle();
    expect(rig.isCovered, isFalse);
  });
}
