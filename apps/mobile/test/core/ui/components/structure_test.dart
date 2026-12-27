import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/components/relay_app_bar.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/components/relay_dialog.dart';
import 'package:relay/core/ui/components/relay_scaffold.dart';
import 'package:relay/core/ui/components/relay_section.dart';
import 'package:relay/core/ui/components/relay_settings_row.dart';
import 'package:relay/core/ui/components/relay_sheet.dart';
import 'package:relay/core/ui/components/relay_step_header.dart';
import 'package:relay/core/ui/components/relay_step_progress.dart';
import 'package:relay/core/ui/tokens/relay_radius.dart';
import 'package:relay/core/ui/tokens/relay_semantic_colors.dart';

import 'harness.dart';

const _contentKey = Key('content');
const _bottomKey = Key('bottom');
const _bannerKey = Key('banner');

void main() {
  group('RelayScaffold', () {
    Widget scaffold({
      RelayContentWidth width = RelayContentWidth.form,
      bool withBottomBar = false,
      bool withBanner = false,
      bool showAppBar = true,
      bool scroll = true,
      String title = 'Sign in',
    }) {
      return RelayScaffold(
        title: title,
        width: width,
        showAppBar: showAppBar,
        scroll: scroll,
        topBanner: withBanner
            ? const SizedBox(key: _bannerKey, height: 32)
            : null,
        bottomBar: withBottomBar
            ? const RelayButton(
                key: _bottomKey,
                label: 'Continue',
                expand: true,
                onPressed: noop,
              )
            : null,
        child: const SizedBox(
          key: _contentKey,
          width: double.infinity,
          height: 40,
        ),
      );
    }

    testWidgets('shows a RelayAppBar with the title, or none', (tester) async {
      await tester.pumpWidget(appHarness(scaffold()));
      expect(find.byType(RelayAppBar), findsOneWidget);
      expect(find.text('Sign in'), findsOneWidget);

      await tester.pumpWidget(appHarness(scaffold(showAppBar: false)));
      expect(find.byType(RelayAppBar), findsNothing);
    });

    testWidgets('form content is at most 440 dp, centred', (tester) async {
      usePhone(tester, size: const Size(1000, 800));
      await tester.pumpWidget(appHarness(scaffold()));
      final content = tester.getRect(find.byKey(_contentKey));
      expect(content.width, 440);
      expect(content.center.dx, 500);
    });

    testWidgets('list content is at most 640 dp, centred', (tester) async {
      usePhone(tester, size: const Size(1000, 800));
      await tester.pumpWidget(
        appHarness(scaffold(width: RelayContentWidth.list)),
      );
      final content = tester.getRect(find.byKey(_contentKey));
      expect(content.width, 640);
      expect(content.center.dx, 500);
    });

    testWidgets('gutters are xl for forms and lg for lists', (tester) async {
      usePhone(tester);
      await tester.pumpWidget(appHarness(scaffold()));
      expect(tester.getRect(find.byKey(_contentKey)).left, 24);
      await tester.pumpWidget(
        appHarness(scaffold(width: RelayContentWidth.list)),
      );
      expect(tester.getRect(find.byKey(_contentKey)).left, 16);
    });

    testWidgets('scroll false hands the whole body to the child', (
      tester,
    ) async {
      usePhone(tester);
      await tester.pumpWidget(appHarness(scaffold(scroll: false)));
      expect(
        find.ancestor(
          of: find.byKey(_contentKey),
          matching: find.byType(SingleChildScrollView),
        ),
        findsNothing,
      );
      expect(tester.getRect(find.byKey(_contentKey)).width, 360);
    });

    testWidgets('the top banner sits right under the app bar', (tester) async {
      await tester.pumpWidget(appHarness(scaffold(withBanner: true)));
      final bar = tester.getRect(find.byType(RelayAppBar));
      final banner = tester.getRect(find.byKey(_bannerKey));
      expect(banner.top, bar.bottom);
      expect(
        tester.getRect(find.byKey(_contentKey)).top,
        greaterThan(banner.bottom),
      );
    });

    testWidgets('the bottom bar is pinned lg above the bottom edge', (
      tester,
    ) async {
      usePhone(tester);
      await tester.pumpWidget(appHarness(scaffold(withBottomBar: true)));
      final bottom = tester.getRect(find.byKey(_bottomKey));
      expect(bottom.bottom, 800 - 16);
      expect(bottom.width, 360 - 48);
    });

    testWidgets('the bottom bar lifts above the keyboard', (tester) async {
      usePhone(tester);
      tester.view.viewInsets = const FakeViewPadding(bottom: 300);
      await tester.pumpWidget(appHarness(scaffold(withBottomBar: true)));
      expect(tester.getRect(find.byKey(_bottomKey)).bottom, 800 - 300 - 16);
    });

    testWidgets('fits at 200% text scale (UID-011)', (tester) async {
      usePhone(tester);
      await tester.pumpWidget(
        appHarness(
          textScaler: doubleText,
          scaffold(
            title: 'Choose a handle people can find you by',
            withBottomBar: true,
            withBanner: true,
          ),
        ),
      );
      expect(tester.takeException(), isNull);
    });
  });

  group('RelayAppBar', () {
    Widget page({
      String? subtitle,
      bool large = false,
      String title = 'Chats',
      List<Widget>? actions,
    }) {
      return Scaffold(
        appBar: RelayAppBar(
          title: Text(title),
          subtitle: subtitle,
          large: large,
          actions: actions,
        ),
        body: ListView(
          children: [
            for (var i = 0; i < 40; i++)
              SizedBox(height: 48, child: Text('Row $i')),
          ],
        ),
      );
    }

    Material barMaterial(WidgetTester tester) => tester.widget<Material>(
      find
          .descendant(of: find.byType(AppBar), matching: find.byType(Material))
          .first,
    );

    testWidgets('a titleLarge title with a labelMedium subtitle', (
      tester,
    ) async {
      await tester.pumpWidget(appHarness(page(subtitle: '@asha')));
      final theme = Theme.of(tester.element(find.byType(RelayAppBar)));
      expect(find.text('Chats'), findsOneWidget);
      final subtitle = tester.widget<Text>(find.text('@asha'));
      expect(subtitle.style?.fontSize, theme.textTheme.labelMedium?.fontSize);
      expect(subtitle.style?.color, theme.colorScheme.onSurfaceVariant);
      final title = tester.widget<DefaultTextStyle>(
        find
            .ancestor(
              of: find.text('Chats'),
              matching: find.byType(DefaultTextStyle),
            )
            .first,
      );
      expect(title.style.fontSize, theme.textTheme.titleLarge?.fontSize);
      expect(title.style.fontFamily, theme.textTheme.titleLarge?.fontFamily);
      expect(title.maxLines, 1);
      expect(title.overflow, TextOverflow.ellipsis);
    });

    testWidgets('is 56 dp, or 112 dp when large', (tester) async {
      await tester.pumpWidget(appHarness(page()));
      expect(tester.getSize(find.byType(AppBar)).height, 56);
      await tester.pumpWidget(appHarness(page(large: true)));
      expect(tester.getSize(find.byType(AppBar)).height, 112);
    });

    testWidgets('turns surfaceContainer on scroll, without a shadow', (
      tester,
    ) async {
      await tester.pumpWidget(appHarness(page()));
      final scheme = schemeOf(tester, find.byType(RelayAppBar));
      expect(barMaterial(tester).color, scheme.surface);
      expect(barMaterial(tester).elevation, 0);

      await tester.drag(find.byType(ListView), const Offset(0, -300));
      await tester.pumpAndSettle();
      expect(barMaterial(tester).color, scheme.surfaceContainer);
      expect(barMaterial(tester).elevation, 0);
    });

    testWidgets('a pushed page gets a "Back" arrow that pops', (tester) async {
      await tester.pumpWidget(
        appHarness(
          Builder(
            builder: (context) => Scaffold(
              appBar: const RelayAppBar(title: Text('Chats')),
              body: RelayButton(
                label: 'Open',
                onPressed: () => Navigator.of(context).push(
                  MaterialPageRoute<void>(
                    builder: (_) => page(title: 'Devices'),
                  ),
                ),
              ),
            ),
          ),
        ),
      );
      expect(find.byIcon(Icons.arrow_back_rounded), findsNothing);
      await tester.tap(find.text('Open'));
      await tester.pumpAndSettle();
      expect(find.byIcon(Icons.arrow_back_rounded), findsOneWidget);
      expect(find.byTooltip('Back'), findsOneWidget);
      final back = tester.getSize(find.byTooltip('Back'));
      expect(back.width, greaterThanOrEqualTo(48));
      expect(back.height, greaterThanOrEqualTo(48));
      await tester.tap(find.byTooltip('Back'));
      await tester.pumpAndSettle();
      expect(find.text('Devices'), findsNothing);
    });

    testWidgets('shows actions', (tester) async {
      await tester.pumpWidget(
        appHarness(
          page(
            actions: [
              IconButton(
                tooltip: 'Search',
                icon: const Icon(Icons.search_rounded),
                onPressed: noop,
              ),
            ],
          ),
        ),
      );
      expect(find.byTooltip('Search'), findsOneWidget);
    });

    testWidgets('a long title ellipsizes at 200% text (UID-011)', (
      tester,
    ) async {
      usePhone(tester);
      await tester.pumpWidget(
        appHarness(
          textScaler: doubleText,
          page(
            title: '@a_really_long_handle_that_keeps_going',
            subtitle: 'Connecting to the server…',
          ),
        ),
      );
      expect(tester.takeException(), isNull);
    });
  });

  group('RelayStepHeader', () {
    testWidgets('progress, then the title and body', (tester) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(
        harness(
          const RelayStepHeader(
            title: 'Pick a handle',
            body: 'This is how people find you.',
            step: 2,
            stepCount: 3,
          ),
        ),
      );
      final theme = Theme.of(tester.element(find.byType(RelayStepHeader)));
      final title = tester.widget<Text>(find.text('Pick a handle'));
      expect(title.style, theme.textTheme.headlineLarge);
      final body = tester.widget<Text>(
        find.text('This is how people find you.'),
      );
      expect(body.style?.color, theme.colorScheme.onSurfaceVariant);
      expect(body.style?.fontSize, theme.textTheme.bodyLarge?.fontSize);

      // The bars stand in one row with the words "Step 2 of 3".
      final progress = tester.getRect(
        find
            .ancestor(
              of: find.byType(RelayStepProgress),
              matching: find.byType(Row),
            )
            .first,
      );
      final titleRect = tester.getRect(find.text('Pick a handle'));
      final bodyRect = tester.getRect(
        find.text('This is how people find you.'),
      );
      expect(
        titleRect.top - progress.bottom,
        24,
        reason: 'xl after the progress row',
      );
      expect(bodyRect.top - titleRect.bottom, 8, reason: 'sm');

      expect(find.bySemanticsLabel('Step 2 of 3'), findsOneWidget);
      expect(
        tester.getSemantics(find.text('Pick a handle')),
        isSemantics(isHeader: true),
      );
      semantics.dispose();
    });

    testWidgets('takes a custom step label', (tester) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(
        harness(
          const RelayStepHeader(
            title: 'Check your email',
            step: 3,
            stepCount: 3,
            stepLabel: 'Last step',
          ),
        ),
      );
      expect(find.bySemanticsLabel('Last step'), findsOneWidget);
      semantics.dispose();
    });

    testWidgets('no progress without a step', (tester) async {
      await tester.pumpWidget(
        harness(const RelayStepHeader(title: 'Welcome back')),
      );
      expect(find.byType(RelayStepProgress), findsNothing);
      expect(find.text('Welcome back'), findsOneWidget);
    });

    testWidgets('fits at 200% text scale (UID-011)', (tester) async {
      usePhone(tester);
      await tester.pumpWidget(
        harness(
          textScaler: doubleText,
          const Padding(
            padding: EdgeInsets.all(24),
            child: RelayStepHeader(
              title: 'Choose a handle people can find you by',
              body: 'You can change it later from the You tab in settings.',
              step: 1,
              stepCount: 3,
            ),
          ),
        ),
      );
      expect(tester.takeException(), isNull);
    });
  });

  group('RelayStepProgress', () {
    Widget progress(int step, {bool reduceMotion = false}) {
      return harness(
        reduceMotion: reduceMotion,
        SizedBox(
          width: 308,
          child: RelayStepProgress(
            step: step,
            count: 3,
            semanticsLabel: 'Step $step of 3',
          ),
        ),
      );
    }

    Finder segments() => find.byType(AnimatedFractionallySizedBox);

    double fillWidth(WidgetTester tester, int index) => tester
        .getSize(
          find.descendant(
            of: segments().at(index),
            matching: find.byType(ColoredBox),
          ),
        )
        .width;

    testWidgets('count pill segments, 4 dp tall, xs apart', (tester) async {
      await tester.pumpWidget(progress(2));
      expect(segments(), findsNWidgets(3));
      final first = tester.getRect(segments().at(0));
      final second = tester.getRect(segments().at(1));
      expect(first.height, 4);
      expect(second.left - first.right, 4);
      expect(first.width, 100);
    });

    testWidgets('done, current and upcoming use their theme roles', (
      tester,
    ) async {
      await tester.pumpWidget(progress(2));
      expect(fillWidth(tester, 0), 100);
      expect(fillWidth(tester, 1), 0);
      expect(fillWidth(tester, 2), 0);
      final scheme = schemeOf(tester, find.byType(RelayStepProgress));
      final colors = RelaySemanticColors.of(
        tester.element(find.byType(RelayStepProgress)),
      );
      final fill = tester.widget<ColoredBox>(
        find.descendant(
          of: segments().at(0),
          matching: find.byType(ColoredBox),
        ),
      );
      expect(fill.color, colors.stepDone.fill);
      final track = tester.widget<Container>(
        find
            .ancestor(of: segments().at(2), matching: find.byType(Container))
            .first,
      );
      expect(track.color, scheme.outlineVariant);
      final current = tester.widget<Container>(
        find
            .ancestor(of: segments().at(1), matching: find.byType(Container))
            .first,
      );
      expect(current.color, colors.stepNow.fill);
    });

    testWidgets('screen readers hear "Step 2 of 3" once', (tester) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(progress(2));
      expect(find.bySemanticsLabel('Step 2 of 3'), findsOneWidget);
      semantics.dispose();
    });

    testWidgets('the fill animates over medium', (tester) async {
      await tester.pumpWidget(progress(1));
      await tester.pumpWidget(progress(3));
      await tester.pump(const Duration(milliseconds: 100));
      expect(fillWidth(tester, 1), inExclusiveRange(0, 100));
      await tester.pump(const Duration(milliseconds: 200));
      expect(fillWidth(tester, 1), 100);
    });

    testWidgets('the fill is instant under reduced motion (UID-012)', (
      tester,
    ) async {
      await tester.pumpWidget(progress(1, reduceMotion: true));
      await tester.pumpWidget(progress(3, reduceMotion: true));
      await tester.pump();
      expect(fillWidth(tester, 1), 100);
      expect(tester.takeException(), isNull);
    });
  });

  group('RelaySection', () {
    Widget section({String? title}) => RelaySection(
      title: title,
      children: const [
        RelaySettingsRow(title: 'Devices'),
        RelaySettingsRow(title: 'Privacy'),
        RelaySettingsRow(title: 'About'),
      ],
    );

    testWidgets('a header and a card with inset dividers', (tester) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(harness(section(title: 'Account')));
      final theme = Theme.of(tester.element(find.byType(RelaySection)));
      final header = tester.widget<Text>(find.text('Account'));
      expect(header.style?.color, theme.colorScheme.onSurfaceVariant);
      expect(header.style?.fontSize, theme.textTheme.titleSmall?.fontSize);
      expect(
        tester.getSemantics(find.text('Account')),
        isSemantics(isHeader: true),
      );

      final card = tester.widget<Material>(
        find
            .ancestor(of: find.text('Devices'), matching: find.byType(Material))
            .first,
      );
      expect(card.color, theme.colorScheme.surfaceContainerLow);
      expect(
        card.shape,
        RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(RelayRadius.lg),
          side: BorderSide(
            color: RelaySemanticColors.of(
              tester.element(find.byType(RelaySection)),
            ).cardBorder,
          ),
        ),
      );

      final dividers = tester.widgetList<Divider>(find.byType(Divider));
      expect(dividers, hasLength(2));
      for (final divider in dividers) {
        expect(divider.indent, 16);
        expect(divider.endIndent, 16);
        expect(divider.color, theme.colorScheme.outlineVariant);
      }
      semantics.dispose();
    });

    testWidgets('no header without a title', (tester) async {
      await tester.pumpWidget(harness(section()));
      expect(find.byType(Text), findsNWidgets(3));
    });
  });

  group('RelaySettingsRow', () {
    testWidgets('56 dp, or 72 dp with a subtitle', (tester) async {
      await tester.pumpWidget(
        harness(
          const Column(
            children: [
              RelaySettingsRow(key: Key('plain'), title: 'Devices'),
              RelaySettingsRow(
                key: Key('sub'),
                title: 'Devices',
                subtitle: '2 signed in',
              ),
            ],
          ),
        ),
      );
      expect(tester.getSize(find.byKey(const Key('plain'))).height, 56);
      expect(tester.getSize(find.byKey(const Key('sub'))).height, 72);
    });

    testWidgets('a 20 dp icon, bodyLarge title, bodyMedium subtitle', (
      tester,
    ) async {
      await tester.pumpWidget(
        harness(
          const RelaySettingsRow(
            title: 'Devices',
            subtitle: '2 signed in',
            icon: Icons.devices_rounded,
          ),
        ),
      );
      final theme = Theme.of(tester.element(find.byType(RelaySettingsRow)));
      final icon = tester.widget<Icon>(find.byIcon(Icons.devices_rounded));
      expect(icon.size, 20);
      expect(
        icon.color,
        RelaySemanticColors.of(tester.element(find.byType(RelaySettingsRow)))
            .iconTile
            .on,
      );
      final title = tester.widget<Text>(find.text('Devices'));
      expect(title.style?.fontSize, theme.textTheme.bodyLarge?.fontSize);
      expect(title.style?.color, theme.colorScheme.onSurface);
      final subtitle = tester.widget<Text>(find.text('2 signed in'));
      expect(subtitle.style?.fontSize, theme.textTheme.bodyMedium?.fontSize);
      expect(subtitle.style?.color, theme.colorScheme.onSurfaceVariant);
    });

    testWidgets('destructive rows are drawn in error', (tester) async {
      await tester.pumpWidget(
        harness(
          const RelaySettingsRow(
            title: 'Sign out',
            icon: Icons.logout_rounded,
            destructive: true,
          ),
        ),
      );
      final scheme = schemeOf(tester, find.byType(RelaySettingsRow));
      expect(
        tester.widget<Icon>(find.byIcon(Icons.logout_rounded)).color,
        scheme.error,
      );
      expect(
        tester.widget<Text>(find.text('Sign out')).style?.color,
        scheme.error,
      );
    });

    testWidgets('draws a 34 dp colored tile around a 20 dp icon', (
      tester,
    ) async {
      await tester.pumpWidget(
        harness(
          const Column(
            children: [
              RelaySettingsRow(
                key: Key('accent'),
                title: 'Devices',
                icon: Icons.devices_rounded,
              ),
              RelaySettingsRow(
                key: Key('brand'),
                title: 'Settings',
                icon: Icons.settings_rounded,
              ),
              RelaySettingsRow(
                key: Key('error'),
                title: 'Sign out',
                icon: Icons.logout_rounded,
                destructive: true,
              ),
            ],
          ),
        ),
      );
      final scheme = schemeOf(tester, find.byType(Column).first);
      final tile = RelaySemanticColors.of(
        tester.element(find.byType(RelaySettingsRow).first),
      ).iconTile;
      for (final (key, iconData, bg, fg) in [
        ('accent', Icons.devices_rounded, tile.fill, tile.on),
        ('brand', Icons.settings_rounded, tile.fill, tile.on),
        ('error', Icons.logout_rounded, tile.fill, scheme.error),
      ]) {
        final iconFinder = find.descendant(
          of: find.byKey(Key(key)),
          matching: find.byIcon(iconData),
        );
        final icon = tester.widget<Icon>(iconFinder);
        expect(icon.size, 20);
        expect(icon.color, fg);
        final tileFinder = find
            .ancestor(of: iconFinder, matching: find.byType(Container))
            .first;
        final container = tester.widget<Container>(tileFinder);
        expect(tester.getSize(tileFinder), const Size.square(34));
        final box = container.decoration! as BoxDecoration;
        expect(box.color, bg);
        expect(box.borderRadius, BorderRadius.circular(10));
      }
    });

    testWidgets('a chevron, unless a trailing widget replaces it', (
      tester,
    ) async {
      await tester.pumpWidget(
        harness(const RelaySettingsRow(title: 'Devices', chevron: true)),
      );
      expect(find.byIcon(Icons.chevron_right_rounded), findsOneWidget);

      await tester.pumpWidget(
        harness(
          const RelaySettingsRow(
            title: 'Version',
            chevron: true,
            trailing: Text('2.0.0'),
          ),
        ),
      );
      expect(find.byIcon(Icons.chevron_right_rounded), findsNothing);
      expect(find.text('2.0.0'), findsOneWidget);
    });

    testWidgets('a button only when tappable', (tester) async {
      final semantics = tester.ensureSemantics();
      var taps = 0;
      await tester.pumpWidget(
        harness(
          Column(
            children: [
              RelaySettingsRow(title: 'Devices', onTap: () => taps += 1),
              const RelaySettingsRow(title: 'Version'),
            ],
          ),
        ),
      );
      expect(
        tester.getSemantics(find.text('Devices')),
        isSemantics(label: 'Devices', isButton: true, hasTapAction: true),
      );
      expect(
        tester.getSemantics(find.text('Version')),
        isSemantics(isButton: false),
      );
      await tester.tap(find.text('Devices'));
      expect(taps, 1);
      semantics.dispose();
    });

    testWidgets('fits at 200% text scale (UID-011)', (tester) async {
      usePhone(tester);
      await tester.pumpWidget(
        harness(
          textScaler: doubleText,
          RelaySection(
            title: 'Signed-in devices',
            children: [
              RelaySettingsRow(
                title: 'Pixel 9 Pro in the living room',
                subtitle: 'Last active a few minutes ago',
                icon: Icons.phone_android_rounded,
                chevron: true,
                onTap: noop,
              ),
              const RelaySettingsRow(
                title: 'Remove this device',
                icon: Icons.delete_rounded,
                destructive: true,
                trailing: Text('Now'),
              ),
            ],
          ),
        ),
      );
      expect(tester.takeException(), isNull);
    });
  });

  group('RelaySheet', () {
    Widget host(void Function(Object?) onResult) {
      return harness(
        Builder(
          builder: (context) => RelayButton(
            label: 'Open',
            onPressed: () async {
              final result = await RelaySheet.show<String>(
                context,
                title: 'Message options',
                child: Builder(
                  builder: (sheet) => RelayButton(
                    label: 'Copy',
                    onPressed: () => Navigator.of(sheet).pop('copy'),
                  ),
                ),
              );
              onResult(result);
            },
          ),
        ),
      );
    }

    testWidgets('a modal sheet with a handle, title and child', (tester) async {
      usePhone(tester);
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(host((_) {}));
      await tester.tap(find.text('Open'));
      await tester.pumpAndSettle();
      final sheet = tester.widget<BottomSheet>(find.byType(BottomSheet));
      expect(sheet.showDragHandle, isTrue);
      final theme = Theme.of(tester.element(find.byType(BottomSheet)));
      expect(theme.bottomSheetTheme.dragHandleSize, const Size(32, 4));
      expect(theme.bottomSheetTheme.dragHandleColor, theme.colorScheme.outline);
      expect(
        theme.bottomSheetTheme.modalBackgroundColor,
        theme.colorScheme.surfaceContainerHigh,
      );
      final title = tester.widget<Text>(find.text('Message options'));
      expect(title.style, theme.textTheme.headlineSmall);
      expect(
        tester.getSemantics(find.text('Message options')),
        isSemantics(isHeader: true),
      );
      final sheetRect = tester.getRect(find.byType(BottomSheet));
      final copy = tester.getRect(find.widgetWithText(RelayButton, 'Copy'));
      expect(copy.left - sheetRect.left, 24, reason: 'xl padding');
      semantics.dispose();
    });

    testWidgets('returns what the child pops, or null when dismissed', (
      tester,
    ) async {
      final results = <Object?>[];
      await tester.pumpWidget(host(results.add));
      await tester.tap(find.text('Open'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Copy'));
      await tester.pumpAndSettle();
      expect(results, ['copy']);

      await tester.tap(find.text('Open'));
      await tester.pumpAndSettle();
      await tester.tapAt(const Offset(400, 20));
      await tester.pumpAndSettle();
      expect(results, ['copy', null]);
    });

    testWidgets('one that is not draggable has no handle and stays', (
      tester,
    ) async {
      usePhone(tester);
      await tester.pumpWidget(
        harness(
          Builder(
            builder: (context) => RelayButton(
              label: 'Open',
              onPressed: () => RelaySheet.show<void>(
                context,
                title: 'Sending',
                draggable: false,
                child: const PopScope(canPop: false, child: Text('Wait.')),
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.text('Open'));
      await tester.pumpAndSettle();
      final sheet = tester.widget<BottomSheet>(find.byType(BottomSheet));
      expect(sheet.showDragHandle, isFalse);
      final title = find.text('Sending');
      expect(
        tester.getTopLeft(title).dy -
            tester.getTopLeft(find.byType(BottomSheet)).dy,
        24,
        reason: 'xl padding in place of the handle',
      );

      await tester.fling(title, const Offset(0, 400), 2000);
      await tester.pumpAndSettle();
      expect(title, findsOneWidget);
      await tester.tapAt(const Offset(180, 20));
      await tester.pumpAndSettle();
      expect(title, findsOneWidget);
    });

    testWidgets('moves up with the keyboard', (tester) async {
      usePhone(tester);
      tester.view.viewInsets = const FakeViewPadding(bottom: 300);
      await tester.pumpWidget(host((_) {}));
      await tester.tap(find.text('Open'));
      await tester.pumpAndSettle();
      expect(
        tester.getRect(find.widgetWithText(RelayButton, 'Copy')).bottom,
        lessThanOrEqualTo(800 - 300),
      );
    });

    testWidgets('fits at 200% text scale (UID-011)', (tester) async {
      usePhone(tester);
      await tester.pumpWidget(
        harness(
          textScaler: doubleText,
          Builder(
            builder: (context) => RelayButton(
              label: 'Open',
              onPressed: () => RelaySheet.show<void>(
                context,
                title: 'What would you like to do with this message?',
                child: const Text('Copy, delete or retry sending it later.'),
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.text('Open'));
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
    });
  });

  group('RelayDialog.confirm', () {
    Widget host(void Function(bool) onResult, {bool destructive = false}) {
      return harness(
        Builder(
          builder: (context) => RelayButton(
            label: 'Ask',
            onPressed: () async => onResult(
              await RelayDialog.confirm(
                context,
                title: 'Sign out?',
                body: 'You will need your password to sign back in.',
                confirmLabel: 'Sign out',
                cancelLabel: 'Cancel',
                destructive: destructive,
              ),
            ),
          ),
        ),
      );
    }

    testWidgets('confirm is true, cancel and dismiss are false', (
      tester,
    ) async {
      final results = <bool>[];
      await tester.pumpWidget(host(results.add));

      await tester.tap(find.text('Ask'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Sign out'));
      await tester.pumpAndSettle();

      await tester.tap(find.text('Ask'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();

      await tester.tap(find.text('Ask'));
      await tester.pumpAndSettle();
      await tester.tapAt(const Offset(10, 10));
      await tester.pumpAndSettle();

      expect(results, [true, false, false]);
    });

    testWidgets('radius lg, headlineSmall title, right-aligned text actions', (
      tester,
    ) async {
      await tester.pumpWidget(host((_) {}));
      await tester.tap(find.text('Ask'));
      await tester.pumpAndSettle();
      final theme = Theme.of(tester.element(find.byType(AlertDialog)));
      expect(
        theme.dialogTheme.shape,
        RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(RelayRadius.lg),
        ),
      );
      final titleStyle = theme.dialogTheme.titleTextStyle!;
      final headlineSmall = theme.textTheme.headlineSmall!;
      expect(titleStyle.fontSize, headlineSmall.fontSize);
      expect(titleStyle.fontFamily, headlineSmall.fontFamily);
      expect(titleStyle.fontWeight, headlineSmall.fontWeight);
      final actions = tester.widgetList<RelayButton>(
        find.descendant(
          of: find.byType(AlertDialog),
          matching: find.byType(RelayButton),
        ),
      );
      expect(
        actions.map((a) => a.variant),
        everyElement(RelayButtonVariant.text),
      );
      final cancel = tester.getRect(find.text('Cancel'));
      final confirm = tester.getRect(find.text('Sign out'));
      expect(confirm.left, greaterThan(cancel.right));
      final dialog = tester.getRect(
        find
            .descendant(
              of: find.byType(Dialog),
              matching: find.byType(Material),
            )
            .first,
      );
      final confirmButton = tester.getRect(
        find.widgetWithText(RelayButton, 'Sign out'),
      );
      expect(dialog.right - confirmButton.right, lessThanOrEqualTo(24));
    });

    testWidgets('a destructive confirm is drawn in error', (tester) async {
      await tester.pumpWidget(host((_) {}, destructive: true));
      await tester.tap(find.text('Ask'));
      await tester.pumpAndSettle();
      final scheme = schemeOf(tester, find.byType(AlertDialog));
      Color? colorOf(String label) => tester
          .widget<Material>(
            find
                .descendant(
                  of: find.widgetWithText(RelayButton, label),
                  matching: find.byType(Material),
                )
                .first,
          )
          .textStyle
          ?.color;
      expect(colorOf('Sign out'), scheme.error);
      expect(colorOf('Cancel'), scheme.primary);
    });

    testWidgets('fits at 200% text scale (UID-011)', (tester) async {
      usePhone(tester);
      await tester.pumpWidget(
        harness(
          textScaler: doubleText,
          Builder(
            builder: (context) => RelayButton(
              label: 'Ask',
              onPressed: () => RelayDialog.confirm(
                context,
                title: 'Remove this device?',
                body: 'It will be signed out and stop receiving messages.',
                confirmLabel: 'Remove device',
                cancelLabel: 'Keep it',
                destructive: true,
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.text('Ask'));
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
    });
  });
}
