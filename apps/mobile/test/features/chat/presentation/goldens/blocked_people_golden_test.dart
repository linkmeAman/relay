import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:relay/features/chat/data/contacts_repository.dart';
import 'package:relay/features/chat/presentation/screens/blocked_people_screen.dart';

import '../../../../core/ui/goldens/golden_harness.dart';
import '../../../../support/contact_fakes.dart';
import '../../../../support/pump.dart';
import '../../../../support/screen_goldens.dart' show ScreenView;

/// Pictures of the blocked people: names, somebody whose name is hidden, and
/// more to load (UID-040). Linux owns them, see `screen_goldens.dart`.
void main() {
  setUpAll(loadGoldenFonts);
  for (final view in [
    ScreenView.phone,
    ScreenView.small,
    ScreenView.smallText200,
  ]) {
    for (final (theme, look) in [
      ('light', RelayLook.fresh),
      ('dark', RelayLook.pop),
    ]) {
      testWidgets('blocked_people ${view.label} $theme', (tester) async {
        tester.view
          ..devicePixelRatio = 1
          ..physicalSize = view.size;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(
          relayTestApp(
            const BlockedPeopleScreen(),
            overrides: [
              contactsRepositoryProvider.overrideWithValue(_contacts()),
            ],
            textScaler: TextScaler.linear(view.textScale),
            theme: AppTheme.forLook(look),
          ),
        );
        await tester.pumpAndSettle();
        expect(tester.takeException(), isNull);
        if (!Platform.isLinux) return;
        await expectLater(
          find.byType(MaterialApp),
          matchesGoldenFile(
            'screens/${theme}_blocked_people_${view.label}.png',
          ),
        );
      });
    }
  }
}

FakeContactsRepository _contacts() => FakeContactsRepository()
  ..pages = const {
    null: BlockedPeoplePage(
      people: [
        BlockedPerson(userId: 'u-1', handle: 'jolly_otter'),
        BlockedPerson(userId: 'u-2', handle: '', nameHidden: true),
        BlockedPerson(
          userId: 'u-3',
          handle: 'wilhelmina_montgomery_waterhouse',
        ),
      ],
      nextCursor: 'p2',
    ),
    'p2': BlockedPeoplePage(people: []),
  };
