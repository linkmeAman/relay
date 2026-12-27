import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/taste/domain/taste_models.dart';
import 'package:relay/features/taste/presentation/taste_routes.dart';
import 'package:relay/features/taste/presentation/widgets/taste_picture.dart';

import '../../../support/taste_app.dart';

const _network = RelayFailure(RelayErrorCode.network);
const _stale = RelayFailure(RelayErrorCode.stale);
const _leave = 'Leave and delete my Memes data';

void main() {
  late FakeTasteRepository area;
  late TasteApp app;

  Future<void> open(
    WidgetTester tester, {
    String name = TasteRoutes.settingsName,
  }) async {
    area = FakeTasteRepository(tasteMember())..answerCards(2, likes: 1);
    app = TasteApp(area);
    await app.pump(tester, name: name);
  }

  Finder introductions() =>
      find.widgetWithText(SwitchListTile, 'Introduce me to other people.');
  bool introductionsOn(WidgetTester tester) =>
      tester.widget<SwitchListTile>(introductions()).value;

  testWidgets('pause and resume', (tester) async {
    await open(tester);
    await tapText(tester, 'Pause');
    expect(find.textContaining('You are paused'), findsOneWidget);
    await tapText(tester, 'Resume');
    expect(find.textContaining('You are paused'), findsNothing);
    // The switch goes both ways too.
    await tapText(tester, 'Pause');
    await tapText(tester, 'Pause');
    expect(find.textContaining('You are paused'), findsNothing);
    expect(area.called('setPaused'), [
      for (var i = 0; i < 2; i += 1) ...['setPaused true', 'setPaused false'],
    ]);
  });

  testWidgets('the switch moves only once the server confirmed it', (
    tester,
  ) async {
    await open(tester);
    final gate = area.gates['setIntroductions'] = Completer<void>();
    await tester.tap(introductions());
    await tester.pump();
    await tester.tap(introductions());
    await tester.pump();
    expect(introductionsOn(tester), isTrue);
    gate.complete();
    await tester.pumpAndSettle();
    expect(introductionsOn(tester), isFalse);
    expect(area.called('setIntroductions'), hasLength(1));

    area.failures['setIntroductions'] = _network;
    await tester.tap(introductions());
    await tester.pumpAndSettle();
    expect(introductionsOn(tester), isFalse);
    expect(find.textContaining('Cannot reach the server'), findsOneWidget);
  });

  testWidgets('a stale change: said, and the newest state shown', (
    tester,
  ) async {
    await open(tester);
    area
      ..failures['setPaused'] = _stale
      ..current = tasteMember(introductions: false);
    await tapText(tester, 'Pause');
    expect(find.textContaining('changed in the meantime'), findsOneWidget);
    expect(introductionsOn(tester), isFalse);
    expect(find.text('Pause'), findsOneWidget);
  });

  testWidgets('the profile: checked, then saved', (tester) async {
    await open(tester);
    await tapText(tester, 'Your profile');
    expect(app.location, '/memes/settings/profile');
    expect(find.text('Kiwi'), findsOneWidget);
    await typeInto(tester, 'nickname', '  ');
    await tapText(tester, 'Save');
    expect(find.text('Fill this in to go on.'), findsOneWidget);
    // 28 signs to the eye, 56 to the server.
    await typeInto(tester, 'nickname', 'e\u0301' * 28);
    expect(find.text('Use at most 30 characters.'), findsOneWidget);
    expect(area.called('updateProfile'), isEmpty);
    await typeInto(tester, 'nickname', 'Mango');
    await tapText(tester, 'Save');
    expect(app.location, '/memes/settings');
    expect(area.saved!.nickname, 'Mango');
    expect(area.saved!.humourTags, [HumourTag.dry]);
    expect(area.saved!.language, 'en');
    expect(find.text('Mango, Pune'), findsOneWidget);
  });

  testWidgets('a stale profile shows the newest one to decide again', (
    tester,
  ) async {
    await open(tester, name: TasteRoutes.profileName);
    area
      ..failures['updateProfile'] = _stale
      ..current = TasteMember(
        membership: tasteMembership(
          generation: 4,
          profile: const TasteProfile(
            nickname: 'Papaya',
            city: 'Pune',
            language: 'en',
            intent: TasteIntent.open,
            humourTags: [],
          ),
        ),
        answered: 0,
      );
    await typeInto(tester, 'nickname', 'Mango');
    await tapText(tester, 'Save');
    expect(find.textContaining('changed in the meantime'), findsOneWidget);
    expect(find.text('Papaya'), findsOneWidget);
    expect(find.text('Mango'), findsNothing);
    area.failures.clear();
    await tester.pump(const Duration(seconds: 5));
    await tester.pumpAndSettle();
    await tapText(tester, 'Save');
    expect(area.called('updateProfile').last, 'updateProfile m-1 4');
  });

  testWidgets('leaving says what goes and what stays, and then all is gone', (
    tester,
  ) async {
    await open(tester);
    await tapText(tester, _leave);
    for (final words in [
      'are then deleted',
      'at most six days',
      'Your chats and blocks stay',
    ]) {
      expect(find.textContaining(words), findsOneWidget);
    }
    await tapText(tester, 'Cancel');
    expect(area.called('leave'), isEmpty);

    area.failures['leave'] = _network;
    await tapText(tester, _leave);
    await tapText(tester, 'Leave and delete');
    expect(app.location, '/memes/settings');
    expect(find.textContaining('Cannot reach the server'), findsOneWidget);

    area.failures.clear();
    await tapText(tester, _leave);
    await tapText(tester, 'Leave and delete');
    expect(app.location, '/memes');
    expect(find.textContaining('You left Memes'), findsOneWidget);
    expect(find.text('See how it works'), findsOneWidget);
    expect(find.byType(CardFace), findsNothing);
    expect(find.textContaining('of 20'), findsNothing);
  });

  testWidgets('a leave that fails after the page closed is still told', (
    tester,
  ) async {
    await open(tester);
    final gate = area.gates['leave'] = Completer<void>();
    area.failures['leave'] = _network;
    await tapText(tester, _leave);
    await tapText(tester, 'Leave and delete');
    app.router.goNamed(TasteRoutes.hubName);
    await tester.pumpAndSettle();
    gate.complete();
    await tester.pumpAndSettle();
    expect(find.textContaining('Cannot reach the server'), findsOneWidget);
  });

  testWidgets('a leave goes on while the person is away, and says how it '
      'ended', (tester) async {
    for (final fails in [false, true]) {
      await tester.pumpWidget(const SizedBox());
      await open(tester);
      final gate = area.gates['leave'] = Completer<void>();
      if (fails) area.failures['leave'] = _network;
      await tapText(tester, _leave);
      await tapText(tester, 'Leave and delete');
      await app.goAway(tester);
      await app.comeBack(tester, name: TasteRoutes.settingsName, settle: false);
      await tester.tap(find.text(_leave));
      await tester.pump();
      expect(find.text('Leave and delete?'), findsNothing);
      await app.goAway(tester);
      gate.complete();
      await tester.pumpAndSettle();
      expect(
        find.textContaining(fails ? 'Cannot reach the server' : 'You left'),
        findsOneWidget,
      );
      expect(app.location, TasteApp.elsewhere);
      expect(area.called('leave'), hasLength(1));
      await app.comeBack(tester);
      expect(
        fails
            ? find.byTooltip('Memes settings')
            : find.text('See how it works'),
        findsOneWidget,
      );
    }
  });

  testWidgets('a confirmation of the old account leaves nothing', (
    tester,
  ) async {
    await open(tester);
    await tapText(tester, _leave);
    final next = FakeTasteRepository(tasteMember(id: 'm-2'));
    app.changeAccount(next);
    await tester.pumpAndSettle();
    await tapText(tester, 'Leave and delete');
    expect(next.called('leave'), isEmpty);
    expect(area.called('leave'), isEmpty);
    expect(app.location, '/memes/settings');
  });

  testWidgets('a form of the old account is not kept', (tester) async {
    await open(tester, name: TasteRoutes.profileName);
    await typeInto(tester, 'nickname', 'Mango');
    app.changeAccount(FakeTasteRepository(tasteMember(id: 'm-2')));
    await tester.pumpAndSettle();
    expect(find.text('Mango'), findsNothing);
    expect(find.text('Kiwi'), findsOneWidget);
  });
}
