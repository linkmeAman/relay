import 'package:relay/core/ui/theme/relay_look.dart';

import 'dart:async';

import 'package:flutter/semantics.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/components/relay_message_bubble.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/data/saved_messages_repository.dart';
import 'package:relay/features/chat/data/draft_models.dart';
import 'package:relay/features/chat/presentation/screens/chat_info_screen.dart';
import 'package:relay/features/chat/presentation/screens/chats_screen.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';
import 'package:relay/features/chat/presentation/widgets/composer.dart';

import '../../../../core/ui/goldens/golden_harness.dart';
import '../../../../support/chat_fakes.dart';
import '../../../../support/pump.dart';
import '../../../../support/saved_messages_fake.dart';

const _failure = RelayFailure(RelayErrorCode.storage);

const _unreadable = 'Your unsent text could not be loaded.';
const _notSaved =
    'Not saved on this phone yet. If Relay closes now, this text is lost.';
const _tooLong = 'Too long to be kept. If Relay closes, this text is lost.';
const _unanswered = "Relay can't tell yet whether this was sent.";

/// Two chats without messages, so every text on screen is the composer's.
FakeChatRepository _phone() => FakeChatRepository()
  ..conversations = [
    conversation(preview: null, kind: PreviewKind.none),
    conversation(
      id: 'c-2',
      peerHandle: 'bob',
      preview: null,
      kind: PreviewKind.none,
    ),
  ]
  ..messages = {'c-1': const [], 'c-2': const []};

/// What the phone holds now, for an app that starts anew: nothing of the one
/// before, which was ended without a word, reaches it.
FakeChatRepository _afterKill(FakeChatRepository phone) => _phone()
  ..drafts.addAll(phone.drafts)
  ..messages = {
    for (final MapEntry(:key, :value) in phone.messages.entries)
      key: [...value],
  };

/// Starts the app side with nothing in memory and opens [location].
Future<GoRouter> _start(
  WidgetTester tester,
  FakeChatRepository phone, {
  String location = '/conversations/c-1',
}) async {
  final router = GoRouter(
    initialLocation: AppRoutes.chats,
    routes: [
      GoRoute(
        path: AppRoutes.chats,
        name: AppRoutes.chatsName,
        builder: (context, state) => const ChatsScreen(),
      ),
      GoRoute(
        path: AppRoutes.conversation,
        name: AppRoutes.conversationName,
        builder: (context, state) => ConversationScreen(
          conversationId:
              state.pathParameters[AppRoutes.conversationIdParam] ?? '',
        ),
        routes: [
          GoRoute(
            path: AppRoutes.chatInfoSegment,
            name: AppRoutes.chatInfoName,
            builder: (context, state) => ChatInfoScreen(
              conversationId:
                  state.pathParameters[AppRoutes.conversationIdParam] ?? '',
            ),
          ),
        ],
      ),
    ],
  );
  addTearDown(router.dispose);
  await tester.pumpWidget(
    ProviderScope(
      key: UniqueKey(),
      overrides: [
        chatRepositoryProvider.overrideWithValue(phone),
        savedMessagesRepositoryProvider.overrideWithValue(
          FakeSavedMessagesRepository(),
        ),
      ],
      child: MaterialApp.router(
        theme: AppTheme.forLook(RelayLook.fresh),
        localizationsDelegates: AppLocalizations.localizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        routerConfig: router,
      ),
    ),
  );
  await tester.pumpAndSettle();
  if (location != AppRoutes.chats) {
    unawaited(router.push<void>(location));
    await tester.pumpAndSettle();
  }
  return router;
}

Finder get _field => find.byType(TextField);

TextField _box(WidgetTester tester) => tester.widget<TextField>(_field);

String _text(WidgetTester tester) => _box(tester).controller!.text;

Future<void> _type(WidgetTester tester, String text) async {
  await tester.enterText(_field, text);
  await tester.pump();
}

Future<void> _back(WidgetTester tester) async {
  await tester.tap(find.byTooltip('Back'));
  await tester.pumpAndSettle();
  expect(find.byType(ConversationScreen), findsNothing);
}

Future<void> _open(WidgetTester tester, String handle) async {
  await tester.tap(find.text('@$handle'));
  await tester.pumpAndSettle();
  expect(find.byType(ConversationScreen), findsOneWidget);
}

VoidCallback? _action(WidgetTester tester, Finder button) => tester
    .widget<ButtonStyleButton>(
      find.ancestor(
        of: button,
        matching: find.byWidgetPredicate((w) => w is ButtonStyleButton),
      ),
    )
    .onPressed;

VoidCallback? _sendAction(WidgetTester tester) => tester
    .widget<IconButton>(
      find.ancestor(
        of: find.byTooltip('Send'),
        matching: find.byType(IconButton),
      ),
    )
    .onPressed;

/// The words of every live region on screen by semantics node: what a screen
/// reader says when it appears or changes.
Map<int, String> _liveRegions(WidgetTester tester) {
  final found = <int, String>{};
  void visit(SemanticsNode node) {
    final data = node.getSemanticsData();
    if (data.flagsCollection.isLiveRegion) found[node.id] = data.label;
    node.visitChildren((child) {
      visit(child);
      return true;
    });
  }

  visit(tester.getSemantics(find.byType(MaterialApp)));
  return found;
}

void main() {
  testWidgets('DT-45 a new app side shows the stored text, ready to go on', (
    tester,
  ) async {
    final phone = _phone();
    await _start(tester, phone);
    await _type(tester, ' Half a\nthought ');
    await tester.pump(const Duration(seconds: 1));

    await _start(tester, _afterKill(phone));
    expect(_text(tester), ' Half a\nthought ');
    await tester.tap(_field);
    await tester.pump();
    expect(_sendAction(tester), isNotNull);
    await _start(tester, _afterKill(phone));
    await tester.showKeyboard(_field);
    expect(
      _box(tester).controller!.selection,
      const TextSelection.collapsed(offset: 16),
    );
  });

  testWidgets('DT-46 while it is read the box is quiet and takes no typing', (
    tester,
  ) async {
    final phone = _phone()
      ..drafts['c-1'] = 'Stored'
      ..draftGate = Completer<void>();
    await _start(tester, phone);
    final place = tester.getRect(_field);
    expect(_box(tester).readOnly, isTrue);
    expect(_box(tester).enabled, isTrue, reason: 'it does not look disabled');
    await tester.tap(_field);
    await tester.pump();
    expect(tester.testTextInput.isVisible, isFalse);
    expect(_sendAction(tester), isNull);
    expect(find.byType(CircularProgressIndicator), findsNothing);
    expect(find.text(_unreadable), findsNothing);
    expect(phone.draftCalls, ['open']);

    phone.draftGate!.complete();
    await tester.pumpAndSettle();
    expect(_text(tester), 'Stored');
    expect(_box(tester).readOnly, isFalse);
    expect(tester.getRect(_field), place, reason: 'nothing jumps');
    // The tap from before is not lost.
    expect(tester.testTextInput.isVisible, isTrue);
    expect(_box(tester).controller!.selection.baseOffset, 6);
  });

  testWidgets('DT-47 it says so when the text can not be read', (tester) async {
    final semantics = tester.ensureSemantics();
    final phone = _phone()
      ..drafts['c-1'] = 'Stored'
      ..failures['openDraft'] = _failure;
    await _start(tester, phone);
    expect(find.text(_unreadable), findsOneWidget);
    expect(_box(tester).readOnly, isTrue);
    expect(_sendAction(tester), isNull);
    final said = _liveRegions(tester);
    expect(said.values, [_unreadable]);

    // It fails again: the line stays in its place.
    phone.draftGate = Completer<void>();
    await tester.tap(find.text('Try again'));
    await tester.pump();
    expect(_action(tester, find.text('Try again')), isNull);
    expect(_liveRegions(tester), said);
    phone.draftGate!.complete();
    await tester.pumpAndSettle();
    expect(_liveRegions(tester), said);
    await tester.pump(const Duration(minutes: 1));
    expect(phone.draftCalls, ['open', 'open'], reason: 'nothing is saved');
    expect(phone.drafts['c-1'], 'Stored');

    phone.failures.remove('openDraft');
    await tester.tap(find.text('Try again'));
    await tester.pumpAndSettle();
    expect(find.text(_unreadable), findsNothing);
    expect(find.text('Try again'), findsNothing);
    expect(_text(tester), 'Stored');
    expect(_box(tester).readOnly, isFalse);
    semantics.dispose();
  });

  group('DT-50 the text is saved at once', () {
    testWidgets('on Back, before the page has gone', (tester) async {
      final phone = _phone();
      await _start(tester, phone);
      await _type(tester, 'Half');
      phone.draftCalls.clear();
      await tester.tap(find.byTooltip('Back'));
      await tester.pump();
      expect(find.byType(ConversationScreen), findsOneWidget);
      expect(phone.draftCalls, ['leave Half']);
      await tester.pumpAndSettle();
      expect(phone.draftCalls, ['leave Half']);
    });

    testWidgets('on the info page, and the way back changes nothing', (
      tester,
    ) async {
      final phone = _phone();
      final router = await _start(tester, phone);
      await _type(tester, 'Half');
      phone.draftCalls.clear();
      unawaited(router.push<void>('/conversations/c-1/info'));
      await tester.pump();
      await tester.pump();
      expect(phone.draftCalls, ['save Half']);
      await tester.pumpAndSettle();
      router.pop();
      await tester.pumpAndSettle();
      expect(phone.draftCalls, ['save Half']);
      expect(_text(tester), 'Half');
      // The chat list has not heard of it yet.
      await _back(tester);
      expect(phone.draftCalls, ['save Half', 'leave Half']);
    });

    testWidgets('on the way to another chat, which has its own', (
      tester,
    ) async {
      final phone = _phone()..drafts['c-2'] = 'For Bob';
      final router = await _start(tester, phone);
      await _type(tester, 'For Alice');
      phone.draftCalls.clear();
      router.go('/conversations/c-2');
      await tester.pumpAndSettle();
      expect(phone.draftCalls, unorderedEquals(['leave For Alice', 'open']));
      expect(_text(tester), 'For Bob');
      expect(phone.drafts, {'c-1': 'For Alice', 'c-2': 'For Bob'});
    });

    testWidgets('when it leaves from below another page', (tester) async {
      final phone = _phone();
      final router = await _start(tester, phone);
      await _type(tester, 'Half');
      unawaited(router.push<void>('/conversations/c-1/info'));
      await tester.pumpAndSettle();
      phone.draftCalls.clear();
      router.go(AppRoutes.chats);
      await tester.pumpAndSettle();
      expect(phone.draftCalls, ['leave Half']);
    });
  });

  testWidgets('DT-51 ended before a save is complete: the text before it', (
    tester,
  ) async {
    final phone = _phone();
    await _start(tester, phone);
    await _type(tester, 'One');
    await tester.pump(const Duration(seconds: 1));
    phone.draftGate = Completer<void>();
    await _type(tester, 'One two');
    await tester.pump(const Duration(seconds: 1));
    expect(phone.draftCalls.last, 'save One two');

    await _start(tester, _afterKill(phone));
    expect(_text(tester), 'One');
    phone.draftGate!.complete();
  });

  testWidgets('DT-53 ended around a send: a draft or a message, never both', (
    tester,
  ) async {
    final phone = _phone();
    await _start(tester, phone);
    await _type(tester, 'Hello');
    await tester.pump(const Duration(seconds: 1));
    final before = _afterKill(phone);
    phone.draftGate = Completer<void>();
    await tester.tap(find.byTooltip('Send'));
    await tester.pump();
    final during = _afterKill(phone);
    phone.draftGate!.complete();
    phone.draftGate = null;
    await tester.pumpAndSettle();
    final after = _afterKill(phone);

    for (final (killed, text, messages) in [
      (before, 'Hello', 0),
      (during, 'Hello', 0),
      (after, '', 1),
    ]) {
      await _start(tester, killed);
      expect(_text(tester), text);
      expect(killed.messages['c-1'], hasLength(messages));
      expect(find.byType(RelayMessageBubble), findsNWidgets(messages));
    }
  });

  for (final (name, answer) in [
    ('unknown', const DraftSendUnknown()),
    ('without an answer', const DraftSendNoAnswer()),
  ]) {
    testWidgets('DT-54 a send that stays $name holds the box until it is '
        'answered', (tester) async {
      final phone = _phone()..sendAnswers.add(answer);
      await _start(tester, phone);
      await _type(tester, 'Hello');
      await tester.pump(const Duration(seconds: 1));
      phone.draftCalls.clear();
      await tester.tap(find.byTooltip('Send'));
      await tester.pumpAndSettle();
      final sent = phone.draftCalls.single;
      expect(sent, startsWith('send '));
      expect(find.text(_unanswered), findsOneWidget);
      expect(find.byType(SnackBar), findsNothing);
      expect(_text(tester), 'Hello');
      expect(_box(tester).readOnly, isTrue);
      expect(tester.testTextInput.isVisible, isFalse);
      expect(_sendAction(tester), isNull);

      await _back(tester);
      await _open(tester, 'alice');
      expect(find.text(_unanswered), findsOneWidget);
      expect(_text(tester), 'Hello');
      expect(_box(tester).readOnly, isTrue);

      phone.draftCalls.clear();
      await tester.tap(find.text('Try again'));
      await tester.pumpAndSettle();
      expect(phone.draftCalls, [sent], reason: 'the same text and id');
      expect(find.text(_unanswered), findsNothing);
      expect(_text(tester), isEmpty);
      expect(_box(tester).readOnly, isFalse);
      expect(phone.messages['c-1'], hasLength(1));
      expect(find.byType(RelayMessageBubble), findsOneWidget);
      expect(phone.drafts, isEmpty);
    });
  }

  for (final (name, composing, kept) in [
    (
      'behind the sent text goes on',
      const TextRange(start: 6, end: 9),
      const TextRange(start: 1, end: 4),
    ),
    (
      'that touches the sent text ends',
      const TextRange(start: 3, end: 9),
      TextRange.empty,
    ),
  ]) {
    testWidgets('a half-composed word $name', (tester) async {
      final phone = _phone()..sendGate = Completer<void>();
      await _start(tester, phone);
      await _type(tester, 'Hello');
      await tester.tap(find.byTooltip('Send'));
      await tester.pump();
      tester.testTextInput.updateEditingValue(
        TextEditingValue(
          text: 'Hello you',
          selection: const TextSelection.collapsed(offset: 9),
          composing: composing,
        ),
      );
      await tester.pump();
      phone.sendGate!.complete();
      await tester.pumpAndSettle();
      expect(
        _box(tester).controller!.value,
        TextEditingValue(
          text: ' you',
          selection: const TextSelection.collapsed(offset: 4),
          composing: kept,
        ),
      );
    });
  }

  testWidgets('DT-55 a save that fails says so once, until one works', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    final phone = _phone()..failures['saveDraft'] = _failure;
    await _start(tester, phone);
    await _type(tester, 'Half');
    expect(find.text(_notSaved), findsNothing);
    await tester.pump(const Duration(seconds: 1));
    await tester.pump();
    expect(find.text(_notSaved), findsOneWidget);
    final said = _liveRegions(tester);
    expect(said.values, [_notSaved]);
    await _type(tester, 'Half a');
    await tester.pump(const Duration(seconds: 1));
    await tester.pump();
    expect(_liveRegions(tester), said, reason: 'not said again');
    expect(_box(tester).readOnly, isFalse);

    await _back(tester);
    await _open(tester, 'alice');
    expect(_text(tester), 'Half a');
    expect(find.text(_notSaved), findsOneWidget);

    phone.failures.remove('saveDraft');
    await _type(tester, 'Half a thought');
    await tester.pump(const Duration(seconds: 1));
    await tester.pump();
    expect(find.text(_notSaved), findsNothing);
    expect(phone.drafts['c-1'], 'Half a thought');
    semantics.dispose();
  });

  testWidgets('a restarted engine is opened again, and the text is saved', (
    tester,
  ) async {
    final phone = _phone();
    await _start(tester, phone);
    phone.saveAnswers.add(DraftSaveResult.notOpen);
    phone.draftCalls.clear();
    await _type(tester, 'Half');
    await tester.pump(const Duration(seconds: 1));
    await tester.pump();
    expect(phone.draftCalls, ['save Half', 'open', 'save Half']);
    expect(phone.drafts['c-1'], 'Half');
    expect(find.text(_notSaved), findsNothing);

    phone.sendAnswers.add(const DraftSendNotOpen());
    phone.draftCalls.clear();
    await tester.tap(find.byTooltip('Send'));
    await tester.pumpAndSettle();
    expect(phone.draftCalls, hasLength(3));
    expect(phone.draftCalls[1], 'open');
    expect(phone.messages['c-1'], hasLength(1));
    expect(_text(tester), isEmpty);
    expect(phone.drafts, isEmpty);
  });

  testWidgets('a replaced box saves nothing more; the next visit has its own', (
    tester,
  ) async {
    final phone = _phone()..saveAnswers.add(DraftSaveResult.replaced);
    await _start(tester, phone);
    phone.draftCalls.clear();
    await _type(tester, 'Half');
    await tester.pump(const Duration(seconds: 1));
    await tester.pump();
    expect(_box(tester).readOnly, isTrue);
    expect(find.text(_notSaved), findsOneWidget);
    await tester.pump(const Duration(minutes: 1));
    await _back(tester);
    expect(phone.draftCalls, ['save Half']);

    await _open(tester, 'alice');
    expect(phone.draftCalls, ['save Half', 'open']);
    expect(_box(tester).readOnly, isFalse);
  });

  testWidgets('a text too long to be kept says so next to "too long to send"', (
    tester,
  ) async {
    final phone = _phone()..saveAnswers.add(DraftSaveResult.tooLong);
    await _start(tester, phone);
    await _type(tester, 'a' * 65537);
    await tester.pump(const Duration(seconds: 1));
    await tester.pump();
    expect(find.text(_tooLong), findsOneWidget);
    expect(find.text('That message is too long.'), findsOneWidget);
    await _type(tester, 'a');
    await tester.pump(const Duration(seconds: 1));
    await tester.pump();
    expect(find.text(_tooLong), findsNothing);
    expect(phone.drafts['c-1'], 'a');
  });

  testWidgets('DT-56 two screens of a chat share the text; what the other '
      'phone does changes neither it nor the cursor', (tester) async {
    final phone = _phone();
    await tester.pumpWidget(
      relayTestApp(
        const Scaffold(
          body: Column(
            children: [
              Composer(key: Key('a'), conversationId: 'c-1'),
              Composer(key: Key('b'), conversationId: 'c-1'),
            ],
          ),
        ),
        overrides: [
          chatRepositoryProvider.overrideWithValue(phone),
          savedMessagesRepositoryProvider.overrideWithValue(
            FakeSavedMessagesRepository(),
          ),
        ],
      ),
    );
    await tester.pumpAndSettle();
    expect(phone.draftCalls, ['open'], reason: 'one owner');
    Finder field(String key) =>
        find.descendant(of: find.byKey(Key(key)), matching: _field);
    TextEditingController text(String key) =>
        tester.widget<TextField>(field(key)).controller!;

    await tester.enterText(field('a'), 'Half a thought');
    await tester.pump();
    expect(text('b').text, 'Half a thought');
    text('a').selection = const TextSelection.collapsed(offset: 4);
    phone
      ..setMessages('c-1', [message(mine: false, sequence: 1)])
      ..setConversations([]);
    await tester.pumpAndSettle();
    expect(text('a').text, 'Half a thought');
    expect(text('a').selection.baseOffset, 4);
    await tester.enterText(field('b'), 'Half');
    await tester.pump(const Duration(seconds: 1));
    expect(text('a').text, 'Half');
    expect(phone.draftCalls, ['open', 'save Half']);
  });

  testWidgets('typing and saving build no message again and read no list', (
    tester,
  ) async {
    final phone = _phone()
      ..messages = {
        'c-1': [message(mine: false, sequence: 1)],
      };
    await _start(tester, phone);
    final reads = phone.watchMessagesCalls;
    final built = <Type>{};
    debugOnRebuildDirtyWidget = (element, _) =>
        built.add(element.widget.runtimeType);
    try {
      await _type(tester, 'Half');
      await tester.pump(const Duration(seconds: 1));
      await tester.pump();
      expect(phone.draftCalls.last, 'save Half');
      expect(built, contains(Composer));
      expect(built, isNot(contains(RelayMessageBubble)));
      expect(built, isNot(contains(ListView)));
      expect(built, isNot(contains(ConversationScreen)));
      built.clear();
      await _type(tester, 'Half a');
      await tester.pump(const Duration(milliseconds: 999));
      built.clear();
      await tester.pump(const Duration(milliseconds: 1));
      await tester.pump();
      expect(phone.draftCalls.last, 'save Half a');
      expect(built, isNot(contains(Composer)), reason: 'a save shows nothing');
    } finally {
      debugOnRebuildDirtyWidget = null;
    }
    expect(phone.watchMessagesCalls, reads);
  });

  group('DT-58 at 360x640 with 200% text over the keyboard', () {
    setUpAll(loadGoldenFonts);

    for (final brightness in Brightness.values) {
      for (final (name, line, button, arrange) in [
        (
          'the text can not be read',
          _unreadable,
          true,
          (FakeChatRepository phone) => phone.failures['openDraft'] = _failure,
        ),
        (
          'a send has no answer',
          _unanswered,
          true,
          (FakeChatRepository phone) =>
              phone.sendAnswers.add(const DraftSendUnknown()),
        ),
        (
          'a save failed',
          _notSaved,
          false,
          (FakeChatRepository phone) => phone.failures['saveDraft'] = _failure,
        ),
        (
          'the text is too long to be kept',
          _tooLong,
          false,
          (FakeChatRepository phone) =>
              phone.saveAnswers.add(DraftSaveResult.tooLong),
        ),
      ]) {
        testWidgets('$name, ${brightness.name}', (tester) async {
          tester.view
            ..devicePixelRatio = 1
            ..physicalSize = const Size(360, 640)
            ..padding = const FakeViewPadding(top: 24)
            ..viewInsets = const FakeViewPadding(bottom: 280);
          tester.platformDispatcher
            ..textScaleFactorTestValue = 2
            ..platformBrightnessTestValue = brightness;
          addTearDown(tester.view.reset);
          addTearDown(tester.platformDispatcher.clearAllTestValues);
          final phone = _phone();
          arrange(phone);
          await tester.pumpWidget(
            ProviderScope(
              overrides: [
                chatRepositoryProvider.overrideWithValue(phone),
                savedMessagesRepositoryProvider.overrideWithValue(
                  FakeSavedMessagesRepository(),
                ),
              ],
              child: MaterialApp(
                theme: AppTheme.forLook(RelayLook.fresh),
                darkTheme: AppTheme.forLook(RelayLook.pop),
                localizationsDelegates: AppLocalizations.localizationsDelegates,
                supportedLocales: AppLocalizations.supportedLocales,
                home: const ConversationScreen(conversationId: 'c-1'),
              ),
            ),
          );
          await tester.pumpAndSettle();
          if (!_box(tester).readOnly) {
            await _type(tester, 'Hello');
            await tester.pump(const Duration(seconds: 1));
            await tester.pump();
            if (line == _unanswered) await tester.tap(find.byTooltip('Send'));
            await tester.pumpAndSettle();
          }

          const room = Rect.fromLTRB(0, 24, 360, 360);
          void expectWhole(Finder finder) {
            final rect = tester.getRect(finder);
            expect(room.expandToInclude(rect), room, reason: '$finder $rect');
          }

          expect(tester.takeException(), isNull);
          expectWhole(find.text(line));
          expectWhole(find.byTooltip('Send'));
          expectWhole(_field);
          if (button) {
            final tryAgain = find.ancestor(
              of: find.text('Try again'),
              matching: find.byWidgetPredicate((w) => w is ButtonStyleButton),
            );
            expectWhole(tryAgain);
            expect(tester.getSize(tryAgain).height, greaterThanOrEqualTo(48));
            expect(tester.getSize(tryAgain).width, greaterThanOrEqualTo(48));
          }
          await expectLater(tester, meetsGuideline(textContrastGuideline));

          if (button) return;
          // Six lines need more room than there is: the box moves then.
          await _type(tester, List.filled(9, 'line').join('\n'));
          await tester.pumpAndSettle();
          expect(tester.takeException(), isNull);
          for (final finder in [find.byTooltip('Send'), find.text(line)]) {
            await tester.ensureVisible(finder);
            await tester.pumpAndSettle();
            expectWhole(finder);
          }
          await tester.tap(find.byTooltip('Send'));
        });
      }
    }
  });
}
