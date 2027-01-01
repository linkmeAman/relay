import 'dart:async';

import 'package:flutter/semantics.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/router/app_router.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/components/relay_avatar.dart';
import 'package:relay/core/ui/components/relay_button.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/chat/application/saved_messages_providers.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/data/saved_messages_repository.dart';
import 'package:relay/features/chat/presentation/screens/chat_info_screen.dart';
import 'package:relay/features/chat/presentation/screens/saved_messages_screen.dart';
import 'package:relay/features/profile/data/profile_repository.dart';
import 'package:relay/features/profile/presentation/screens/you_screen.dart';

import '../../../support/chat_fakes.dart';
import '../../../support/fakes.dart';
import '../../../support/pump.dart';
import '../../../support/saved_messages_fake.dart';

final _account = NotifierProvider<_Account, bool>(_Account.new);

class _Account extends Notifier<bool> {
  @override
  bool build() => false;

  void change() => state = true;
}

SavedMessage item(
  String id,
  String chat,
  String? name,
  String text, {
  bool deleted = false,
}) => SavedMessage(
  messageId: id,
  conversationId: chat,
  peerName: name,
  peerDeleted: deleted,
  senderIsMe: false,
  text: text,
  sentAt: DateTime.utc(2026, 12, 20),
  savedAt: DateTime.utc(2026, 12, 21),
);

UnavailableSavedMessage missing(String id) => UnavailableSavedMessage(
  messageId: id,
  conversationId: 'c-1',
  savedAt: DateTime.utc(2026),
);

class Reads extends FakeSavedMessagesRepository {
  Completer<void>? gate;
  bool fail = false;
  @override
  Future<SavedMessages> savedMessages({
    String? conversationId,
    String? query,
  }) async {
    await gate?.future;
    if (fail) throw StateError('read failed');
    return super.savedMessages(conversationId: conversationId, query: query);
  }
}

Future<void> pumpPage(
  WidgetTester tester,
  FakeSavedMessagesRepository saved, {
  FakeChatRepository? chat,
  String? conversationId,
  TextScaler scale = TextScaler.noScaling,
  TextDirection direction = TextDirection.ltr,
}) async {
  await tester.pumpWidget(
    relayTestApp(
      Directionality(
        textDirection: direction,
        child: SavedMessagesScreen(conversationId: conversationId),
      ),
      textScaler: scale,
      overrides: [
        chatRepositoryProvider.overrideWithValue(chat ?? FakeChatRepository()),
        savedMessagesRepositoryProvider.overrideWithValue(saved),
      ],
    ),
  );
  await tester.pump();
}

void main() {
  testWidgets('500 entries build lazily and search keeps focus', (
    tester,
  ) async {
    final saved = FakeSavedMessagesRepository()
      ..items.addAll([
        for (var i = 0; i < 500; i++) item('m$i', 'c-1', 'Alice', 'Message $i'),
      ]);
    addTearDown(saved.changes.close);
    await pumpPage(tester, saved);
    await tester.pumpAndSettle();
    expect(find.byTooltip('Remove from saved').evaluate().length, lessThan(50));
    final field = find.byType(TextField);
    await tester.tap(field);
    await tester.enterText(field, 'Message 42');
    await tester.pump(const Duration(milliseconds: 300));
    await tester.pumpAndSettle();
    expect(tester.widget<TextField>(field).controller!.text, 'Message 42');
    expect(
      tester
          .state<EditableTextState>(find.byType(EditableText))
          .widget
          .focusNode
          .hasFocus,
      isTrue,
    );
    await tester.enterText(field, 'Message 4');
    await tester.pump(const Duration(milliseconds: 300));
    await tester.pumpAndSettle();
    expect(
      tester
          .state<EditableTextState>(find.byType(EditableText))
          .widget
          .focusNode
          .hasFocus,
      isTrue,
    );
  });

  for (final accountChange in [false, true]) {
    testWidgets(
      'active unavailable load is cancelled on ${accountChange ? 'account change' : 'departure'}',
      (tester) async {
        final saved = FakeSavedMessagesRepository()
          ..unavailable.addAll([missing('first'), missing('second')])
          ..loadGate = Completer<void>();
        final next = FakeSavedMessagesRepository();
        final oldChat = FakeChatRepository();
        final nextChat = FakeChatRepository();
        addTearDown(saved.changes.close);
        addTearDown(next.changes.close);
        final container = ProviderContainer(
          overrides: [
            chatRepositoryProvider.overrideWith(
              (ref) => ref.watch(_account) ? nextChat : oldChat,
            ),
            savedMessagesRepositoryProvider.overrideWith(
              (ref) => ref.watch(_account) ? next : saved,
            ),
          ],
        );
        addTearDown(container.dispose);
        await tester.pumpWidget(
          UncontrolledProviderScope(
            container: container,
            child: MaterialApp(
              theme: AppTheme.forLook(RelayLook.fresh),
              localizationsDelegates: AppLocalizations.localizationsDelegates,
              supportedLocales: AppLocalizations.supportedLocales,
              home: const SavedMessagesScreen(),
            ),
          ),
        );
        await tester.pumpAndSettle();
        await tester.tap(find.text('Load'));
        await tester.pump();
        expect(saved.loadCalls, ['first']);
        if (accountChange) {
          container.read(_account.notifier).change();
          await tester.pump();
        } else {
          await tester.pumpWidget(const SizedBox.shrink());
        }
        await tester.pump();
        expect(saved.cancelledLoads, ['first']);
        expect(saved.loadCalls, ['first']);
        expect(next.loadCalls, isEmpty);
      },
    );
  }

  testWidgets('loading, empty, error and retry', (tester) async {
    final saved = Reads()..gate = Completer<void>();
    addTearDown(saved.changes.close);
    await pumpPage(tester, saved);
    expect(find.text('Loading saved messages…'), findsOneWidget);
    saved.gate!.complete();
    await tester.pumpAndSettle();
    expect(
      find.text('Hold a message and tap Save to find it here.'),
      findsOneWidget,
    );
    saved.fail = true;
    saved.changes.add(null);
    await tester.pump(const Duration(milliseconds: 200));
    await tester.pumpAndSettle();
    expect(find.text("Couldn't load saved messages."), findsOneWidget);
    saved.fail = false;
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(
      find.text('Hold a message and tap Save to find it here.'),
      findsOneWidget,
    );
  });

  testWidgets('filters, search, remove and undo', (tester) async {
    final saved = FakeSavedMessagesRepository()
      ..items.addAll([
        item('m1', 'c-1', 'Alice', 'First message'),
        item('m2', 'c-2', 'Bob', 'Second message'),
      ]);
    addTearDown(saved.changes.close);
    await pumpPage(tester, saved);
    await tester.pumpAndSettle();
    await tester.tap(find.widgetWithText(ChoiceChip, '@Bob'));
    await tester.pumpAndSettle();
    expect(find.text('First message'), findsNothing);
    expect(find.text('Second message'), findsOneWidget);
    await tester.enterText(find.byType(TextField), 'absent');
    await tester.pump(const Duration(milliseconds: 300));
    await tester.pumpAndSettle();
    expect(find.text('No saved messages found.'), findsOneWidget);
    await tester.enterText(find.byType(TextField), '');
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.byTooltip('Remove from saved'));
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('Remove from saved'));
    await tester.pumpAndSettle();
    expect(saved.unsaveCalls, 1);
    await tester.tap(find.text('Undo'));
    await tester.pumpAndSettle();
    expect(saved.saveCalls, 1);
    expect(find.text('Second message'), findsOneWidget);
  });

  testWidgets('entries and filters name people like every other page', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(800, 1600)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final saved = FakeSavedMessagesRepository()
      ..items.addAll([
        item('m1', 'c-1', 'mika', 'From Mika'),
        item('m2', 'c-2', 'gone', 'To somebody', deleted: true),
        item('m3', 'c-3', null, 'From nobody known'),
      ]);
    addTearDown(saved.changes.close);
    await pumpPage(tester, saved);
    await tester.pumpAndSettle();
    for (final (name, text, avatar) in [
      ('@mika', 'From Mika', 'mika'),
      ('Deleted user', 'To somebody', null),
      ('Unknown person', 'From nobody known', null),
    ]) {
      expect(find.widgetWithText(ChoiceChip, name), findsOneWidget);
      final entry = find.ancestor(
        of: find.text(text),
        matching: find.byType(InkWell),
      );
      expect(
        find.descendant(of: entry, matching: find.text(name)),
        findsOneWidget,
      );
      expect(
        tester
            .widget<RelayAvatar>(
              find.descendant(of: entry, matching: find.byType(RelayAvatar)),
            )
            .handle,
        avatar,
      );
    }
    expect(find.text('mika'), findsNothing);
    expect(find.textContaining('gone'), findsNothing);
    await tester.tap(find.widgetWithText(ChoiceChip, 'Deleted user'));
    await tester.pumpAndSettle();
    expect(find.text('To somebody'), findsOneWidget);
    expect(find.text('From Mika'), findsNothing);
  });

  testWidgets('the @ stays in front of the name from right to left', (
    tester,
  ) async {
    final saved = FakeSavedMessagesRepository()
      ..items.add(item('m1', 'c-1', 'mika', 'From Mika'));
    addTearDown(saved.changes.close);
    await pumpPage(tester, saved, direction: TextDirection.rtl);
    await tester.pumpAndSettle();
    expect(find.text('\u2066@mika\u2069'), findsOneWidget);
  });

  testWidgets('the search field is its own target for a screen reader', (
    tester,
  ) async {
    final saved = FakeSavedMessagesRepository()
      ..items.addAll([
        item('m1', 'c-1', 'mika', 'From Mika'),
        item('m2', 'c-2', 'bob', 'From Bob'),
      ]);
    addTearDown(saved.changes.close);
    final semantics = tester.ensureSemantics();
    await pumpPage(tester, saved);
    await tester.pumpAndSettle();
    final field = find.byType(TextField);
    final node = find.semantics
        .byPredicate((node) => node.flagsCollection.isTextField)
        .evaluate()
        .single;
    expect(
      node,
      isSemantics(
        label: 'Search saved messages',
        isTextField: true,
        hasTapAction: true,
        hasFocusAction: true,
      ),
    );
    var area = node.rect;
    for (SemanticsNode? at = node; at != null; at = at.parent) {
      if (at.transform case final transform?) {
        area = MatrixUtils.transformRect(transform, area);
      }
    }
    // The root counts in physical pixels.
    final ratio = tester.view.devicePixelRatio;
    final drawn = tester.getRect(field);
    expect(area.top / ratio, moreOrLessEquals(drawn.top, epsilon: 0.01));
    expect(area.bottom / ratio, moreOrLessEquals(drawn.bottom, epsilon: 0.01));
    expect(area.left / ratio, moreOrLessEquals(drawn.left, epsilon: 0.01));
    expect(area.right / ratio, moreOrLessEquals(drawn.right, epsilon: 0.01));
    semantics.dispose();
  });

  testWidgets('unavailable entries load independently and removal asks once', (
    tester,
  ) async {
    final saved = FakeSavedMessagesRepository()
      ..unavailable.addAll([missing('gone'), missing('failure')])
      ..loadFailures.add('failure')
      ..loadGate = Completer<void>();
    addTearDown(saved.changes.close);
    await pumpPage(tester, saved);
    await tester.pumpAndSettle();
    expect(
      find.text("2 saved messages can't be shown right now"),
      findsOneWidget,
    );
    await tester.tap(find.text('Load'));
    await tester.pump();
    expect(find.text('Loading 0 of 2…'), findsOneWidget);
    saved.loadGate!.complete();
    await tester.pumpAndSettle();
    expect(saved.loadCalls, ['gone', 'failure']);
    expect(find.textContaining("Some saved messages are gone"), findsOneWidget);
    expect(
      find.textContaining("Some saved messages couldn't be loaded"),
      findsOneWidget,
    );
    await tester.tap(find.text('Remove'));
    await tester.pumpAndSettle();
    expect(find.text('Remove unavailable saved messages?'), findsOneWidget);
    await tester.tap(find.text('Remove').last);
    await tester.pumpAndSettle();
    expect(saved.unavailable, isEmpty);
    expect(saved.unsaveCalls, 2);
  });

  testWidgets('offline disables load and a chat filter limits the list', (
    tester,
  ) async {
    final saved = FakeSavedMessagesRepository()
      ..unavailable.add(missing('gone'))
      ..items.addAll([
        item('m1', 'c-1', 'Alice', 'Here'),
        item('m2', 'c-2', 'Bob', 'Elsewhere'),
      ]);
    addTearDown(saved.changes.close);
    await pumpPage(
      tester,
      saved,
      chat: FakeChatRepository()..phase = ConnectionPhase.offline,
      conversationId: 'c-1',
    );
    await tester.pumpAndSettle();
    expect(find.text('Here'), findsOneWidget);
    expect(find.text('Elsewhere'), findsNothing);
    expect(
      tester
          .widget<RelayButton>(find.widgetWithText(RelayButton, 'Load'))
          .onPressed,
      isNull,
    );
  });

  testWidgets('320 wide, 200 percent and RTL keep named targets usable', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(320, 640)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final saved = FakeSavedMessagesRepository()
      ..items.addAll([
        item('m1', 'c-1', 'Alice', 'A saved message'),
        item(
          'm2',
          'c-2',
          'An exceptionally long person name for this filter',
          'Another message',
        ),
      ]);
    addTearDown(saved.changes.close);
    final semantics = tester.ensureSemantics();
    await pumpPage(
      tester,
      saved,
      scale: doubleTextScaler,
      direction: TextDirection.rtl,
    );
    await tester.pumpAndSettle();
    await tester.scrollUntilVisible(
      find.text('A saved message'),
      150,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.ensureVisible(find.byTooltip('Remove from saved').first);
    await tester.pumpAndSettle();
    expect(
      tester.getSize(find.byTooltip('Remove from saved').first).shortestSide,
      greaterThanOrEqualTo(48),
    );
    final remove = find.bySemanticsLabel('Remove from saved').first;
    expect(remove, findsOneWidget);
    expect(
      tester.getSemantics(remove),
      isSemantics(
        label: 'Remove from saved',
        isButton: true,
        hasTapAction: true,
        isEnabled: true,
      ),
    );
    expect(tester.takeException(), isNull);
    semantics.dispose();
  });

  testWidgets('entry tap uses the named chat route and message id', (
    tester,
  ) async {
    final saved = FakeSavedMessagesRepository()
      ..items.add(item('m1', 'c-1', 'Alice', 'A saved message'));
    addTearDown(saved.changes.close);
    final router = GoRouter(
      initialLocation: AppRoutes.savedMessages,
      routes: [
        GoRoute(
          path: AppRoutes.savedMessages,
          builder: (_, _) => const SavedMessagesScreen(),
        ),
        GoRoute(
          path: AppRoutes.conversation,
          name: AppRoutes.conversationName,
          builder: (_, state) => Text(
            '${state.pathParameters[AppRoutes.conversationIdParam]}:${state.uri.queryParameters[AppRoutes.messageIdParam]}',
          ),
        ),
      ],
    );
    addTearDown(router.dispose);
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          chatRepositoryProvider.overrideWithValue(FakeChatRepository()),
          savedMessagesRepositoryProvider.overrideWithValue(saved),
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
    await tester.tap(find.text('A saved message'));
    await tester.pumpAndSettle();
    expect(find.text('c-1:m1'), findsOneWidget);
    expect(
      appRedirect(
        status: SessionStatus.signedIn,
        updateRequired: false,
        uri: Uri.parse(AppRoutes.savedMessages),
      ),
      isNull,
    );
  });

  testWidgets('both entry rows are shown by default', (tester) async {
    await tester.pumpWidget(
      relayTestApp(
        const YouScreen(),
        overrides: [
          profileRepositoryProvider.overrideWithValue(FakeProfileRepository()),
        ],
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Saved messages'), findsOneWidget);
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pumpWidget(
      relayTestApp(
        const ChatInfoScreen(conversationId: 'c-1'),
        overrides: [
          chatRepositoryProvider.overrideWithValue(FakeChatRepository()),
        ],
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Saved messages'), findsOneWidget);
  });
  testWidgets('the rows open saved messages and chat info supplies its filter', (
    tester,
  ) async {
    final router = GoRouter(
      initialLocation: AppRoutes.you,
      routes: [
        GoRoute(path: AppRoutes.you, builder: (_, _) => const YouScreen()),
        GoRoute(
          path: AppRoutes.conversation,
          routes: [
            GoRoute(
              path: AppRoutes.chatInfoSegment,
              builder: (_, state) => ChatInfoScreen(
                conversationId:
                    state.pathParameters[AppRoutes.conversationIdParam]!,
              ),
            ),
          ],
          builder: (_, _) => const SizedBox(),
        ),
        GoRoute(
          path: AppRoutes.savedMessages,
          name: AppRoutes.savedMessagesName,
          builder: (_, state) => Text(
            'filter:${state.uri.queryParameters[AppRoutes.conversationIdParam] ?? "all"}',
          ),
        ),
      ],
    );
    addTearDown(router.dispose);
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          profileRepositoryProvider.overrideWithValue(FakeProfileRepository()),
          chatRepositoryProvider.overrideWithValue(FakeChatRepository()),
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
    await tester.ensureVisible(find.text('Saved messages'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Saved messages'));
    await tester.pumpAndSettle();
    expect(find.text('filter:all'), findsOneWidget);
    router.go('/conversations/c-1/info');
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.text('Saved messages'));
    await tester.tap(find.text('Saved messages'));
    await tester.pumpAndSettle();
    expect(find.text('filter:c-1'), findsOneWidget);
  });
  testWidgets('undo cannot write to a different account', (tester) async {
    final saved = FakeSavedMessagesRepository()
      ..items.add(item('m1', 'c-1', 'Alice', 'A saved message'));
    addTearDown(saved.changes.close);
    final container = ProviderContainer(
      overrides: [
        chatRepositoryProvider.overrideWithValue(FakeChatRepository()),
        savedMessagesRepositoryProvider.overrideWithValue(saved),
      ],
    );
    addTearDown(container.dispose);
    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: container,
        child: MaterialApp(
          theme: AppTheme.forLook(RelayLook.fresh),
          localizationsDelegates: AppLocalizations.localizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          home: const SavedMessagesScreen(),
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.byTooltip('Remove from saved'));
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('Remove from saved'));
    await tester.pumpAndSettle();
    expect(find.text('Undo'), findsOneWidget);
    container.invalidate(savedMessageLoaderProvider);
    await tester.pump();
    await tester.tap(find.text('Undo'));
    await tester.pumpAndSettle();
    expect(saved.saveCalls, 0);
  });
}
