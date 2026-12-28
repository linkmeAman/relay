import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/components/relay_report_sent_page.dart';
import 'package:relay/core/ui/components/relay_report_sheet.dart';

import 'harness.dart';

const _reasons = [
  RelayReportReason('a', 'First reason'),
  RelayReportReason('b', 'Second reason'),
];

/// Opens the sheet and puts what it gives back in [answers].
Future<void> _open(WidgetTester tester, List<String?> answers) async {
  await tester.pumpWidget(
    appHarness(
      Scaffold(
        body: Builder(
          builder: (context) => TextButton(
            onPressed: () async => answers.add(
              await RelayReportSheet.show<String>(
                context,
                title: 'Why?',
                intro: 'Nothing is sent yet.',
                reasons: _reasons,
                nextLabel: 'Next',
                cancelLabel: 'Cancel',
              ),
            ),
            child: const Text('Open'),
          ),
        ),
      ),
    ),
  );
  await tester.tap(find.text('Open'));
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('the sheet marks one reason and gives back the last one', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    final answers = <String?>[];
    await _open(tester, answers);
    final next = find.widgetWithText(RelayButton, 'Next');
    expect(tester.widget<RelayButton>(next).onPressed, isNull);

    await tester.tap(find.text('First reason'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Second reason'));
    await tester.pumpAndSettle();
    expect(answers, isEmpty);
    for (final (label, checked) in [
      ('First reason', false),
      ('Second reason', true),
    ]) {
      expect(
        tester.getSemantics(find.bySemanticsLabel(label)),
        isSemantics(
          isChecked: checked,
          isInMutuallyExclusiveGroup: true,
          hasTapAction: true,
        ),
      );
    }
    await tester.tap(next);
    await tester.pumpAndSettle();
    expect(answers, ['b']);
    semantics.dispose();
  });

  testWidgets('a chosen reason keeps Continue and Cancel above the nav bar', (
    tester,
  ) async {
    const bottomInset = 48.0;
    usePhone(tester, size: const Size(360, 640));
    tester.view.padding = const FakeViewPadding(bottom: bottomInset);
    tester.view.viewPadding = const FakeViewPadding(bottom: bottomInset);
    final answers = <String?>[];
    await tester.pumpWidget(
      appHarness(
        Scaffold(
          body: Builder(
            builder: (context) => TextButton(
              onPressed: () async => answers.add(
                await RelayReportSheet.show<String>(
                  context,
                  title: 'Why do you report this person?',
                  intro: 'Choose a reason. Nothing is sent yet.',
                  reasons: const [
                    RelayReportReason('spam', 'Spam or advertising'),
                    RelayReportReason('insults', 'Insults or harassment'),
                    RelayReportReason('underage', 'Seems to be under 18'),
                    RelayReportReason('sexual', 'Sexual content'),
                    RelayReportReason('threats', 'Threats'),
                    RelayReportReason('other', 'Something else'),
                  ],
                  nextLabel: 'Continue',
                  cancelLabel: 'Cancel',
                ),
              ),
              child: const Text('Open'),
            ),
          ),
        ),
        textScaler: doubleText,
      ),
    );
    await tester.tap(find.text('Open'));
    await tester.pumpAndSettle();
    final viewport = tester.getRect(find.byType(SingleChildScrollView));
    expect(viewport.bottom, lessThanOrEqualTo(640 - bottomInset));
    final scrollable = find.byType(Scrollable).first;
    expect(
      tester.state<ScrollableState>(scrollable).position.maxScrollExtent,
      greaterThan(0),
      reason: 'the reasons are taller than the room',
    );
    await tester.scrollUntilVisible(
      find.text('Threats'),
      100,
      scrollable: scrollable,
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Threats').hitTestable());
    await tester.pumpAndSettle();
    final next = find.widgetWithText(RelayButton, 'Continue');
    final cancel = find.widgetWithText(RelayButton, 'Cancel');
    expect(next.hitTestable(), findsOneWidget);
    expect(cancel.hitTestable(), findsOneWidget);
    expect(tester.getRect(next).bottom, lessThanOrEqualTo(viewport.bottom));
    expect(tester.getRect(cancel).bottom, lessThanOrEqualTo(viewport.bottom));
    await tester.tap(cancel);
    await tester.pumpAndSettle();
    expect(answers, [null]);
  });

  testWidgets('Cancel and a tap beside the sheet give back nothing', (
    tester,
  ) async {
    final answers = <String?>[];
    await _open(tester, answers);
    await tester.tap(find.text('First reason'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Open'));
    await tester.pumpAndSettle();
    await tester.tapAt(const Offset(20, 20));
    await tester.pumpAndSettle();
    expect(find.text('Why?'), findsNothing);
    expect(answers, [null, null]);
  });

  for (final (size, scaler) in [
    (const Size(392, 800), TextScaler.noScaling),
    (const Size(320, 640), doubleText),
  ]) {
    testWidgets('the page after it shows every text at ${size.width.round()} '
        'dp', (tester) async {
      final semantics = tester.ensureSemantics();
      usePhone(tester, size: size);
      var taps = 0;
      await tester.pumpWidget(
        appHarness(
          RelayReportSentPage(
            heading: 'Report sent',
            body: 'What happened',
            lines: const [(Icons.schedule_rounded, 'What comes next')],
            actionLabel: 'Back',
            onAction: () => taps += 1,
          ),
          textScaler: scaler,
        ),
      );
      expect(tester.takeException(), isNull);
      expect(
        tester.getSemantics(find.text('Report sent')),
        isSemantics(label: 'Report sent', isHeader: true),
      );
      expect(find.text('What happened'), findsOneWidget);
      expect(find.text('What comes next'), findsOneWidget);
      await tester.tap(find.text('Back'));
      expect(taps, 1);
      semantics.dispose();
    });
  }
}
