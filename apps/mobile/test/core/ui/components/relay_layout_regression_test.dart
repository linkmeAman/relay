import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/components/relay_banner.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/components/relay_empty_view.dart';
import 'package:relay/core/ui/components/relay_scaffold.dart';
import 'package:relay/core/ui/components/relay_step_header.dart';
import 'package:relay/core/ui/components/relay_unread_divider.dart';

import 'harness.dart';

void main() {
  testWidgets('empty guidance is fully rendered at 200 percent', (
    tester,
  ) async {
    usePhone(tester);
    late String message;
    await tester.pumpWidget(
      harness(
        Builder(
          builder: (context) {
            message = AppLocalizations.of(context).chatsEmptyBody;
            return RelayEmptyView.icon(
              icon: Icons.chat_rounded,
              title: 'Chats',
              message: message,
            );
          },
        ),
        textScaler: doubleText,
      ),
    );
    final paragraph = tester.renderObject<RenderParagraph>(find.text(message));
    expect(paragraph.didExceedMaxLines, isFalse);
    expect(tester.takeException(), isNull);
  });
  testWidgets('unread line spans loose available timeline width', (
    tester,
  ) async {
    await tester.pumpWidget(
      harness(
        const Center(
          child: SizedBox(
            width: 320,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.center,
              children: [RelayUnreadDivider(label: 'New messages')],
            ),
          ),
        ),
      ),
    );
    expect(tester.getSize(find.byType(Divider)).width, 320);
  });
  testWidgets('header only reserves progress gap when progress exists', (
    tester,
  ) async {
    for (final progress in [false, true]) {
      await tester.pumpWidget(
        harness(
          RelayStepHeader(
            title: 'Title',
            step: progress ? 1 : null,
            stepCount: progress ? 3 : null,
          ),
        ),
      );
      final headerTop = tester.getTopLeft(find.byType(RelayStepHeader)).dy;
      final titleTop = tester.getTopLeft(find.text('Title')).dy;
      expect(titleTop - headerTop, progress ? greaterThanOrEqualTo(24) : 0);
    }
  });
  testWidgets('short keyboard viewport keeps footer actions reachable', (
    tester,
  ) async {
    usePhone(tester, size: const Size(640, 360));
    var taps = 0;
    await tester.pumpWidget(
      appHarness(
        MediaQuery(
          data: const MediaQueryData(
            size: Size(640, 360),
            viewInsets: EdgeInsets.only(bottom: 200),
          ),
          child: RelayScaffold(
            showAppBar: false,
            bottomBar: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                const SizedBox(height: 240),
                RelayButton(label: 'Continue', onPressed: () => taps++),
              ],
            ),
            child: const SizedBox(key: ValueKey('page-content'), height: 400),
          ),
        ),
      ),
    );
    expect(tester.takeException(), isNull);
    final contentScroll = find
        .ancestor(
          of: find.byKey(const ValueKey('page-content')),
          matching: find.byType(SingleChildScrollView),
        )
        .first;
    expect(tester.getSize(contentScroll).height, greaterThan(0));
    final footerScroll = find
        .ancestor(
          of: find.text('Continue'),
          matching: find.byType(SingleChildScrollView),
        )
        .first;
    await tester.drag(footerScroll, const Offset(0, -400));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Continue'));
    expect(taps, 1);
    expect(
      tester.getBottomRight(find.text('Continue')).dy,
      lessThanOrEqualTo(160),
    );
  });
  for (final (name, height, inset, content) in [
    ('no keyboard, low page', 360.0, 0.0, 180.0),
    ('keyboard, page of a small phone', 560.0, 280.0, 140.0),
    ('keyboard, low page', 280.0, 200.0, 80.0),
    ('keyboard, no room for a touch target', 360.0, 220.0, 140.0),
    ('keyboard, room for a touch target only', 380.0, 200.0, 108.0),
  ]) {
    testWidgets('a tall footer leaves the form its room: $name', (
      tester,
    ) async {
      usePhone(tester, size: Size(640, height));
      tester.view.viewInsets = FakeViewPadding(bottom: inset);
      await tester.pumpWidget(
        appHarness(
          const RelayScaffold(
            showAppBar: false,
            bottomBar: SizedBox(height: 400),
            child: SizedBox(key: ValueKey('page-content'), height: 400),
          ),
        ),
      );
      expect(tester.takeException(), isNull);
      final form = find
          .ancestor(
            of: find.byKey(const ValueKey('page-content')),
            matching: find.byType(SingleChildScrollView),
          )
          .first;
      expect(tester.getSize(form).height, content);
    });
  }
  testWidgets('long banner action stacks at normal scale on narrow widths', (
    tester,
  ) async {
    usePhone(tester);
    var taps = 0;
    await tester.pumpWidget(
      harness(
        SizedBox(
          width: 280,
          child: RelayBanner(
            message: 'A message that needs room',
            kind: RelayBannerKind.info,
            actionLabel: 'Review connection settings and try again',
            onAction: () => taps++,
          ),
        ),
      ),
    );
    expect(tester.takeException(), isNull);
    expect(
      tester.getTopLeft(find.byType(RelayButton)).dy,
      greaterThanOrEqualTo(
        tester.getBottomRight(find.text('A message that needs room')).dy,
      ),
    );
    await tester.tap(find.text('Review connection settings and try again'));
    expect(taps, 1);
  });
}
