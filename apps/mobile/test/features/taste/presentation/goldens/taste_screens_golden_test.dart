import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/app.dart';
import 'package:relay/app/router/app_router.dart';
import 'package:relay/app/taste_switch.dart';
import 'package:relay/core/ui/brand/relay_illustration.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:relay/core/ui/tokens/relay_semantic_colors.dart';
import 'package:relay/features/taste/application/taste_access_controller.dart';
import 'package:relay/features/taste/application/taste_pictures.dart';
import 'package:relay/features/taste/data/taste_repository.dart';
import 'package:relay/features/taste/domain/taste_models.dart';
import 'package:relay/features/taste/presentation/widgets/introduction_watch.dart';

import '../../../../support/screen_goldens.dart';
import '../../../../support/taste_app.dart';

/// Whole-screen pictures of Memes (UID-040). The memes are Relay's own drawn
/// spot illustrations, never real ones.
void main() {
  setUpAll(_drawSamples);
  screenGoldens(tasteScenes);
}

final Map<String, ScreenScene> tasteScenes = {
  'memes_newcomer': _scene(const TasteNewcomer(), views: criticalViews),
  'memes_closed': _scene(
    const TasteUnavailable(leaveId: 'm-1', introductionId: 'i-1'),
    views: criticalViews,
  ),
  'memes_sorting': _scene(tasteMember(), answers: 12, views: criticalViews),
  'memes_waiting': _scene(tasteMember(), answers: 23, views: criticalViews),
  'memes_meet': _scene(
    tasteMember(),
    answers: 23,
    introduction: tasteIntroduction(),
    views: criticalViews,
  ),
  'memes_answered': _scene(
    tasteMember(),
    answers: 23,
    introduction: tasteIntroduction(reply: IntroductionReply.interested),
    views: criticalViews,
  ),
  'memes_match': _scene(
    tasteMember(paused: true),
    answers: 23,
    introduction: tasteIntroduction(conversationId: 'c-9'),
  ),
  'memes_paused': _scene(tasteMember(paused: true), answers: 23),
  'memes_join_consent': _scene(
    const TasteNewcomer(),
    path: '/memes/join',
    views: criticalViews,
  ),
  'memes_join_birth': _scene(
    const TasteNewcomer(),
    path: '/memes/join',
    act: _toBirthDate,
    type: (tester) => tester.enterText(find.byType(TextField), '24 03 1990'),
    views: criticalFieldViews,
  ),
  'memes_join_about': _scene(
    const TasteNewcomer(),
    path: '/memes/join',
    act: _toAbout,
    type: (tester) => tester.enterText(find.byType(TextField).first, 'Kiwi'),
    views: criticalFieldViews,
  ),
  'memes_deck': _scene(
    tasteMember(),
    path: '/memes/cards',
    answers: 12,
    views: criticalViews,
  ),
  'memes_deck_liked': _scene(
    tasteMember(),
    path: '/memes/cards',
    answers: 12,
    act: (tester) => tapText(tester, 'I like it'),
    views: criticalViews,
  ),
  'memes_deck_enough': _scene(
    tasteMember(),
    path: '/memes/cards',
    answers: 19,
    act: (tester) => tapText(tester, 'Not for me'),
    views: criticalViews,
  ),
  'memes_deck_enough_off': _scene(
    tasteMember(introductions: false),
    path: '/memes/cards',
    answers: 19,
    act: (tester) => tapText(tester, 'Not for me'),
    views: criticalViews,
  ),
  'memes_deck_end': _scene(
    tasteMember(),
    path: '/memes/cards',
    answers: 39,
    act: (tester) => tapText(tester, 'I like it'),
    views: criticalViews,
  ),
  'memes_deck_news': _scene(
    tasteMember(),
    path: '/memes/cards',
    answers: 23,
    act: _findSomebody,
    views: criticalViews,
  ),
  'memes_introduction': _scene(
    tasteMember(),
    path: '/memes/introduction',
    introduction: tasteIntroduction(),
    views: criticalViews,
  ),
  'memes_introduction_answered': _scene(
    tasteMember(),
    path: '/memes/introduction',
    introduction: tasteIntroduction(reply: IntroductionReply.interested),
    views: criticalViews,
  ),
  'memes_introduction_not_now': _scene(
    tasteMember(),
    path: '/memes/introduction',
    introduction: tasteIntroduction(reply: IntroductionReply.notNow),
  ),
  'memes_introduction_nobody': _scene(
    tasteMember(),
    path: '/memes/introduction',
    answers: 23,
    views: criticalViews,
  ),
  'memes_report': _scene(
    tasteMember(),
    path: '/memes/introduction',
    introduction: tasteIntroduction(),
    act: _chooseReason,
    views: criticalViews,
  ),
  'memes_report_sent': _scene(
    tasteMember(),
    path: '/memes/introduction',
    introduction: tasteIntroduction(),
    act: _report,
    views: criticalViews,
  ),
  'memes_yours': _scene(
    tasteMember(),
    path: '/memes/yours',
    answers: 23,
    views: criticalViews,
  ),
  'memes_settings': _scene(
    tasteMember(),
    path: '/memes/settings',
    views: criticalViews,
  ),
  'memes_settings_paused': _scene(
    tasteMember(paused: true),
    path: '/memes/settings',
  ),
  'memes_profile': _scene(tasteMember(), path: '/memes/settings/profile'),
};

ScreenScene _scene(
  TasteAccess access, {
  String path = '/memes',
  int answers = 0,
  TasteIntroduction? introduction,
  Future<void> Function(WidgetTester tester)? act,
  Future<void> Function(WidgetTester tester)? type,
  List<ScreenView> views = const [ScreenView.phone],
}) => ScreenScene(
  views: views,
  type: type,
  arrange: (tester) async {
    ProviderScope.containerOf(tester.element(find.byType(RelayApp)))
        .read(appRouterProvider)
        .go(path);
    await tester.pumpAndSettle();
    await act?.call(tester);
    await tester.pumpAndSettle();
    await _showPictures(tester);
  },
  overrides: () => _area(access, answers, introduction),
);

List<Override> _area(
  TasteAccess access,
  int answers,
  TasteIntroduction? introduction,
) {
  final area = _DrawnMemes(access)
    ..answerCards(answers, likes: answers * 2 ~/ 3)
    ..introductionState = (
      introduction: introduction,
      reason: introduction == null ? NoIntroduction.waiting : null,
    );
  for (final (id, tone) in [
    ('card-1', TasteTone.soMe),
    ('card-2', TasteTone.soMe),
    ('card-3', TasteTone.darkButFunny),
    ('card-4', TasteTone.sendingToFriend),
  ].take(answers)) {
    area.kept[id] = TasteCardAnswer(
      cardId: id,
      answer: TasteAnswer.like,
      tone: tone,
    );
  }
  return [
    tasteSwitchProvider.overrideWithValue(true),
    ...tasteOverrides(area),
    tastePictureCheckProvider.overrideWithValue((_) async {}),
    tasteClockProvider.overrideWithValue(() => DateTime(2026, 12, 26, 15)),
  ];
}

class _DrawnMemes extends FakeTasteRepository {
  _DrawnMemes(super.current) : super(cards: 40);

  @override
  Future<Uint8List> picture(String hash) async =>
      _samples[int.parse(hash.split('-').last) % _samples.length];
}

final List<Uint8List> _samples = [];

/// A wide, a square and a tall picture, in colours that no look changes.
Future<void> _drawSamples() async {
  final art = AppTheme.forLook(RelayLook.fresh)
      .extension<RelaySemanticColors>()!
      .art;
  for (final (kind, size, ground) in [
    (RelayIllustrationKind.memeCards, const Size(480, 360), art.paper),
    (RelayIllustrationKind.handoff, const Size(400, 400), art.fill2),
    (RelayIllustrationKind.emptyChats, const Size(360, 480), art.fill3),
  ]) {
    final recorder = ui.PictureRecorder();
    final canvas = Canvas(recorder)
      ..drawRect(Offset.zero & size, Paint()..color = ground)
      ..translate((size.width - 320) / 2, (size.height - 320) / 2);
    RelayIllustrationPainter(
      kind: kind,
      primary: art.fill1,
      primaryContainer: art.paper,
      neutral: art.ink,
      art: art,
    ).paint(canvas, const Size.square(320));
    final image = await recorder.endRecording().toImage(
      size.width.round(),
      size.height.round(),
    );
    final bytes = await image.toByteData(format: ui.ImageByteFormat.png);
    _samples.add(bytes!.buffer.asUint8List());
  }
}

/// Decoding a picture takes real time.
Future<void> _showPictures(WidgetTester tester) async {
  await tester.runAsync(() async {
    for (final element in find.byType(Image).evaluate().toList()) {
      await precacheImage((element.widget as Image).image, element);
    }
  });
  await tester.pumpAndSettle();
}

/// Somebody turns up while the page is open.
Future<void> _findSomebody(WidgetTester tester) async {
  final area = ProviderScope.containerOf(tester.element(find.byType(RelayApp)))
      .read(tasteRepositoryProvider);
  (area as FakeTasteRepository).introductionState = (
    introduction: tasteIntroduction(),
    reason: null,
  );
  await tester.pump(IntroductionWatch.every);
}

Future<void> _toBirthDate(WidgetTester tester) async {
  final consent = find.byType(Checkbox);
  await tester.ensureVisible(consent);
  await tester.pumpAndSettle();
  await tester.tap(consent);
  await tester.pumpAndSettle();
  await tapText(tester, 'Continue');
}

Future<void> _toAbout(WidgetTester tester) async {
  await _toBirthDate(tester);
  await typeInto(tester, 'birth-date', '24 03 1990');
  await tapText(tester, 'Continue');
  await tapText(tester, 'Dry');
  // Back to the top, where the page begins.
  await tester.drag(
    find.byType(SingleChildScrollView).first,
    const Offset(0, 2000),
  );
}

Future<void> _chooseReason(WidgetTester tester) async {
  await tapText(tester, 'Report this person');
  await tapText(tester, 'Insults or harassment');
}

Future<void> _report(WidgetTester tester) async {
  await _chooseReason(tester);
  await tapText(tester, 'Continue');
  await tapText(tester, 'Report and block');
}
