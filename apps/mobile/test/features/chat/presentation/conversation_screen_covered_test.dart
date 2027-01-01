import 'package:relay/core/ui/theme/relay_look.dart';

// Read marking while a full page lies over an open chat (`design/14` §3.2).
// The covering pages are stand-ins on real go_router routes; with the app's own
// router it is the chat's info page.
//
// Every expectation describes the CORRECT behaviour, so a real fault is red.
// Each case checks in this order: the preconditions, the positive control (the
// same chat does mark messages), and only then the behaviour in question. A
// red last assertion therefore cannot come from a broken rig.
//
// `--dart-define=COVER_TRACE=true` prints the timeline of every case.
import 'dart:async';

import 'package:flutter/gestures.dart' show PointerDeviceKind;
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/app/app.dart';
import 'package:relay/app/router/app_router.dart';
import 'package:relay/app/router/page_stack_observer.dart';
import 'package:relay/app/router/routes.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/core/l10n/app_localizations.dart';
import 'package:relay/core/ui/components/relay_badge.dart';
import 'package:relay/core/ui/components/relay_date_chip.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/features/auth/application/session_controller.dart';
import 'package:relay/features/auth/application/session_state.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/data/saved_messages_repository.dart';
import 'package:relay/features/chat/application/conversation_controller.dart';
import 'package:relay/features/chat/presentation/screens/chat_info_screen.dart';
import 'package:relay/features/chat/presentation/screens/conversation_screen.dart';
import 'package:relay/features/chat/presentation/screens/new_chat_screen.dart';
import 'package:relay/services/secure_storage/session_store.dart';

import '../../../support/chat_fakes.dart';
import '../../../support/chat_info_fakes.dart';
import '../../../support/saved_messages_fake.dart';

const bool _printTrace = bool.fromEnvironment('COVER_TRACE');

const String _chat = '/conversations/c-1';
const String _info = '$_chat/info';
const String _third = '$_chat/third';

/// A page without a transition.
const String _instant = '$_chat/instant';

const String _otherChat = '/conversations/c-2';

/// Peer messages that fit the 800 x 600 test screen, and that do not.
const int _short = 4;
const int _long = 40;

/// When the message with [sequence] was sent: one minute after the one before
/// it, always on the same day. A message keeps its time when more arrive, and
/// no case depends on the time of day it runs at.
DateTime _sentAt(int sequence) => DateTime(2026, 12, 9, 9, sequence);

/// [count] peer messages, newest first, one minute apart, sequences 1…count.
/// The oldest [dayBefore] of them are from the day before, so a day line stands
/// above the next one.
List<ChatMessage> _history(int count, {int dayBefore = 0}) {
  return [
    for (var sequence = count; sequence >= 1; sequence -= 1)
      message(
        id: 'm-$sequence',
        mine: false,
        text: 'Message $sequence',
        sequence: sequence,
        at: sequence > dayBefore
            ? _sentAt(sequence)
            : _sentAt(sequence).subtract(const Duration(days: 1)),
      ),
  ];
}

/// Reports each read mark at the moment it is made.
class _LoggingChatRepository extends SummaryChatRepository {
  void Function(int upTo)? onMark;

  /// While set, reading the history fails; the stream goes on.
  bool historyFails = false;

  @override
  Stream<MessageWindow> watchMessages(String conversationId) => super
      .watchMessages(conversationId)
      .map(
        (window) => historyFails
            ? throw const RelayFailure(RelayErrorCode.internal)
            : window,
      );

  @override
  Future<void> markRead(String conversationId, int upToSequence) {
    onMark?.call(upToSequence);
    return super.markRead(conversationId, upToSequence);
  }
}

/// A signed-in session whose state the test changes, as the engine would.
class _TestSession extends SessionController {
  @override
  SessionState build() => const SessionState(
    status: SessionStatus.signedIn,
    serverConfigured: true,
  );

  @override
  Future<void> restore() async {}

  void change(SessionState Function(SessionState) update) =>
      state = update(state);
}

class _Rig {
  _Rig(this.tester, this.repository) : _start = tester.binding.clock.now() {
    repository.onMark = (upTo) => log('MARK $upTo');
  }

  final WidgetTester tester;
  final _LoggingChatRepository repository;
  final PageStackObserver pages = PageStackObserver();
  late final GoRouter router;
  late final ProviderContainer container;

  /// How often the router built the page of the chat.
  int chatPageBuilds = 0;

  /// How often the router ran its redirect.
  int redirects = 0;

  final List<String> _trace = [];
  final DateTime _start;

  /// Test time since the first event.
  int get _elapsed =>
      tester.binding.clock.now().difference(_start).inMilliseconds;

  List<int> get marks => marksOf('c-1');

  List<int> marksOf(String conversationId) => [
    for (final mark in repository.markedRead)
      if (mark.conversationId == conversationId) mark.upTo,
  ];

  String get trace => _trace.join('\n');

  void log(String event) {
    final top = _isBuilt('third')
        ? 'third'
        : _isBuilt('cover') || _anywhere(find.byType(ChatInfoScreen))
        ? 'cover'
        : 'chat';
    final line =
        '${_elapsed.toString().padLeft(5)} ms '
        '[top: $top, chat on stage: ${_chatOnStage()}] $event';
    _trace.add(line);
    if (_printTrace) debugPrint(line);
  }

  bool _isBuilt(String text) => _anywhere(find.text(text, skipOffstage: false));

  bool _anywhere(Finder finder) => finder.evaluate().isNotEmpty;

  bool _chatOnStage() => _anywhere(find.byType(ConversationScreen));

  /// The chat's own list: Chats, two pages below, has one too.
  Finder get _list => find.descendant(
    of: find.byType(ConversationScreen, skipOffstage: false),
    matching: find.byType(ListView, skipOffstage: false),
    skipOffstage: false,
  );

  ScrollPosition get position =>
      tester.widget<ListView>(_list).controller!.position;

  void expectShort() => expect(position.maxScrollExtent, 0, reason: trace);

  void expectLong() =>
      expect(position.maxScrollExtent, greaterThan(100), reason: trace);

  void expectCovered([String page = 'cover']) {
    expect(find.text(page), findsOneWidget, reason: trace);
    expect(find.byType(ConversationScreen), findsNothing, reason: trace);
    expect(
      find.byType(ConversationScreen, skipOffstage: false),
      findsOneWidget,
      reason: trace,
    );
  }

  /// The message is inside the list, on stage and not under another page.
  void expectSeen(String text) {
    expect(find.text(text).hitTestable(), findsOneWidget, reason: trace);
    final list = tester.getRect(_list);
    final row = tester.getRect(find.text(text));
    expect(list.contains(row.topLeft), isTrue, reason: trace);
    expect(list.contains(row.bottomRight), isTrue, reason: trace);
  }

  /// The row exists in the covered chat and has been laid out.
  void expectLaidOutUnderCover(String text) {
    final row = find.text(text, skipOffstage: false);
    expect(row, findsOneWidget, reason: trace);
    expect(tester.renderObject<RenderBox>(row).hasSize, isTrue);
  }

  /// Whether the chat has a row for the message, on stage or not.
  void logRow(int sequence) => log(
    'row "Message $sequence" exists: ${_isBuilt('Message $sequence')}, '
    'chat extent ${position.maxScrollExtent}',
  );

  /// How far the covering page has come in.
  void logSlide() {
    final cover = find.text('cover');
    final opacity = tester
        .widgetList<FadeTransition>(
          find.ancestor(of: cover, matching: find.byType(FadeTransition)),
        )
        .fold(1.0, (value, fade) => value * fade.opacity.value);
    final left = tester
        .getTopLeft(find.ancestor(of: cover, matching: find.byType(Scaffold)))
        .dx;
    log('covering page: left edge $left, opacity $opacity');
  }

  void setHistory(int count, {int dayBefore = 0}) {
    log('messages: $count');
    repository.setMessages('c-1', _history(count, dayBefore: dayBefore));
  }

  void push(String location) {
    log('push $location');
    unawaited(router.push<void>(location));
  }

  Future<void> cover() async {
    push(_info);
    await tester.pumpAndSettle();
    expectCovered();
  }

  /// Pushes over a chat of which another copy lies below.
  Future<void> pushOver(String location) async {
    push(location);
    await tester.pumpAndSettle();
    expect(find.byType(ConversationScreen), findsNothing, reason: trace);
  }

  /// In the real app: opens the info page as a user does.
  Future<void> openInfo() async {
    log('tap on the header');
    await tester.tap(find.bySemanticsLabel(RegExp('^Chat info for @')));
    await tester.pumpAndSettle();
    expect(find.byType(ChatInfoScreen), findsOneWidget, reason: trace);
    expect(find.byType(ConversationScreen), findsNothing, reason: trace);
  }

  /// The newest message that is whole in view, and how
  /// far it is from the bottom of the list.
  (String, double) readingPlace() {
    final list = tester.getRect(_list);
    for (var sequence = 200; sequence >= 1; sequence -= 1) {
      final row = find.text('Message $sequence');
      if (row.hitTestable().evaluate().isEmpty) continue;
      final rect = tester.getRect(row);
      if (rect.top < list.top || rect.bottom > list.bottom) continue;
      return ('Message $sequence', list.bottom - rect.bottom);
    }
    throw StateError('no message in view at offset ${position.pixels}\n$trace');
  }

  /// The message of [place] is still, or again, where the user read it.
  void expectReadingPlace((String, double) place) {
    final row = find.text(place.$1).hitTestable();
    expect(row, findsOneWidget, reason: trace);
    expect(
      tester.getRect(_list).bottom - tester.getRect(row).bottom,
      closeTo(place.$2, 1),
      reason: '$trace\noffset ${position.pixels}',
    );
  }

  /// Stores a second chat with [count] peer messages, "Other 1" and up.
  void addOtherChat(int count) {
    repository.conversations = [
      ...repository.conversations,
      conversation(id: 'c-2', peerHandle: 'bob'),
    ];
    repository.messages['c-2'] = [
      for (var sequence = count; sequence >= 1; sequence -= 1)
        message(
          id: 'o-$sequence',
          conversationId: 'c-2',
          mine: false,
          text: 'Other $sequence',
          sequence: sequence,
          at: _sentAt(sequence),
        ),
    ];
  }

  void signIn(String userId) {
    log('session: $userId');
    (container.read(sessionControllerProvider.notifier) as _TestSession).change(
      (state) => state.copyWith(identity: _identity(userId)),
    );
  }

  Future<void> pushThird() async {
    push(_third);
    await tester.pumpAndSettle();
    expectCovered('third');
  }

  /// Closes the top page, lets its 450 ms movement end and the 300 ms timer
  /// that may follow it.
  Future<void> pop() async {
    log('pop');
    router.pop();
    await tester.pumpAndSettle();
    await tester.pump(const Duration(milliseconds: 400));
    log('pop finished');
  }

  /// Closes the last covering page.
  Future<void> uncover() async {
    await pop();
    expect(find.text('cover', skipOffstage: false), findsNothing);
    expect(find.byType(ConversationScreen), findsOneWidget, reason: trace);
  }

  Future<void> quiet() async {
    await tester.pump();
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    await tester.pump(const Duration(milliseconds: 400));
    log('quiet finished');
  }

  /// Positive control: with the chat in front, a new message is marked.
  Future<void> expectMarkingWorks(int next) async {
    setHistory(next);
    await quiet();
    expectSeen('Message $next');
    expect(marks.last, next, reason: 'positive control\n$trace');
  }

  void lifecycle(List<AppLifecycleState> states) {
    for (final state in states) {
      log('lifecycle ${state.name}');
      tester.binding.handleAppLifecycleStateChanged(state);
    }
  }

  void toBackground() => lifecycle(const [
    AppLifecycleState.inactive,
    AppLifecycleState.hidden,
    AppLifecycleState.paused,
  ]);

  void toForeground() => lifecycle(const [
    AppLifecycleState.hidden,
    AppLifecycleState.inactive,
    AppLifecycleState.resumed,
  ]);

  Future<void> backGesture(String method, [double? progress]) async {
    log('$method ${progress ?? ''}');
    await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
      'flutter/backgesture',
      const StandardMethodCodec().encodeMethodCall(
        MethodCall(
          method,
          progress == null
              ? null
              : <String, dynamic>{
                  'touchOffset': <double>[5 + 300 * progress, 300],
                  'progress': progress,
                  'swipeEdge': 0,
                },
        ),
      ),
      (_) {},
    );
  }
}

SessionIdentity _identity(String userId) =>
    SessionIdentity(userId: userId, deviceId: 'device', sessionId: 'session');

/// Drill-downs as the app router builds them.
Page<void> _drillDown(GoRouterState state, Widget child) =>
    MaterialPage<void>(key: state.pageKey, child: child);

Widget _standIn(String text) => Scaffold(body: Center(child: Text(text)));

/// Routes shaped like the app's, with two stand-in pages over the chat. The
/// refresh and the redirect are wired like `appRouterProvider`; only the guard
/// treats a stand-in path like its chat, because the app has no such route.
GoRouter _testRouter(Ref ref, _Rig rig, String initialLocation) {
  final refresh = ValueNotifier<int>(0);
  final credentialsUnsaved = ValueNotifier<bool>(
    ref.read(sessionControllerProvider).credentialsUnsaved,
  );
  ref.listen(sessionControllerProvider, (previous, next) {
    refresh.value += 1;
    if (credentialsUnsaved.value != next.credentialsUnsaved) {
      credentialsUnsaved.value = next.credentialsUnsaved;
    }
  });
  ref.onDispose(refresh.dispose);
  ref.onDispose(credentialsUnsaved.dispose);
  final router = GoRouter(
    initialLocation: initialLocation,
    observers: [rig.pages],
    refreshListenable: refresh,
    redirect: (context, state) {
      rig.redirects += 1;
      final standIn = const [_info, _third, _instant].contains(state.uri.path);
      return appRedirect(
        status: ref.read(sessionControllerProvider).status,
        updateRequired: false,
        uri: standIn ? Uri.parse(_chat) : state.uri,
      );
    },
    routes: [
      GoRoute(
        path: AppRoutes.chats,
        name: AppRoutes.chatsName,
        pageBuilder: (context, state) => _drillDown(state, _standIn('chats')),
      ),
      GoRoute(
        path: AppRoutes.conversation,
        name: AppRoutes.conversationName,
        pageBuilder: (context, state) {
          rig.chatPageBuilds += 1;
          final id = state.pathParameters[AppRoutes.conversationIdParam] ?? '';
          return _drillDown(
            state,
            ConversationScreen(
              key: ValueKey(id),
              conversationId: id,
              credentialsUnsaved: credentialsUnsaved,
              pages: rig.pages,
            ),
          );
        },
        routes: [
          GoRoute(
            path: 'info',
            pageBuilder: (context, state) =>
                _drillDown(state, _standIn('cover')),
          ),
          GoRoute(
            path: 'third',
            pageBuilder: (context, state) =>
                _drillDown(state, _standIn('third')),
          ),
          GoRoute(
            path: 'instant',
            pageBuilder: (context, state) => NoTransitionPage<void>(
              key: state.pageKey,
              child: _standIn('cover'),
            ),
          ),
        ],
      ),
    ],
  );
  ref.onDispose(router.dispose);
  return router;
}

_LoggingChatRepository _repository(int messages, int lastRead) =>
    _LoggingChatRepository()
      ..conversations = [conversation(lastRead: lastRead)]
      ..messages = {'c-1': _history(messages)};

/// The chat under the test router, at [initialLocation], one frame pumped.
Future<_Rig> _pumpAt(
  WidgetTester tester,
  String initialLocation, {
  required int messages,
  required int lastRead,
}) async {
  final repository = _repository(messages, lastRead);
  final rig = _Rig(tester, repository);
  final routerProvider = Provider<GoRouter>(
    (ref) => _testRouter(ref, rig, initialLocation),
  );
  rig.container = ProviderContainer(
    overrides: [
      chatRepositoryProvider.overrideWithValue(repository),
      savedMessagesRepositoryProvider.overrideWithValue(
        FakeSavedMessagesRepository(),
      ),
      sessionControllerProvider.overrideWith(_TestSession.new),
    ],
  );
  addTearDown(rig.container.dispose);
  rig.router = rig.container.read(routerProvider);
  await tester.pumpWidget(_app(rig));
  return rig;
}

Widget _app(_Rig rig) => UncontrolledProviderScope(
  container: rig.container,
  child: MaterialApp.router(
    theme: AppTheme.forLook(RelayLook.fresh),
    localizationsDelegates: AppLocalizations.localizationsDelegates,
    supportedLocales: AppLocalizations.supportedLocales,
    routerConfig: rig.router,
  ),
);

/// Opens the chat over Chats and waits until its messages are marked.
Future<_Rig> _open(
  WidgetTester tester, {
  required int messages,
  int lastRead = 0,
}) async {
  final rig = await _pumpAt(
    tester,
    AppRoutes.chats,
    messages: messages,
    lastRead: lastRead,
  );
  await _openChat(rig, messages);
  return rig;
}

Future<void> _openChat(_Rig rig, int messages) async {
  await rig.tester.pumpAndSettle();
  rig.push(_chat);
  await rig.tester.pumpAndSettle();
  await rig.tester.pump(const Duration(milliseconds: 400));
  rig.expectSeen('Message $messages');
  messages > 20 ? rig.expectLong() : rig.expectShort();
  expect(rig.marks, [messages], reason: rig.trace);
}

/// The real app and its real router, with the chat open over Chats. With a
/// [secondAccount] the repository belongs to the signed-in user, as in
/// `bootstrap.dart`.
Future<_Rig> _openApp(
  WidgetTester tester, {
  required int messages,
  _LoggingChatRepository? secondAccount,
  void Function(_LoggingChatRepository repository)? beforeOpen,
}) async {
  final repository = _repository(messages, messages);
  beforeOpen?.call(repository);
  final rig = _Rig(tester, repository);
  rig.container = ProviderContainer(
    overrides: [
      chatRepositoryProvider.overrideWith((ref) {
        final user = ref.watch(
          sessionControllerProvider.select((state) => state.identity?.userId),
        );
        return secondAccount != null && user == 'user-2'
            ? secondAccount
            : repository;
      }),
      savedMessagesRepositoryProvider.overrideWithValue(
        FakeSavedMessagesRepository(),
      ),
      sessionControllerProvider.overrideWith(_TestSession.new),
    ],
  );
  addTearDown(rig.container.dispose);
  rig.router = rig.container.read(appRouterProvider);
  await tester.pumpWidget(
    UncontrolledProviderScope(
      container: rig.container,
      child: const RelayApp(),
    ),
  );
  await _openChat(rig, messages);
  return rig;
}

void main() {
  testWidgets('CI-01 short chat, covered: a new message is not marked', (
    tester,
  ) async {
    final rig = await _open(tester, messages: _short, lastRead: _short);
    await rig.cover();
    rig.setHistory(5);
    await rig.quiet();
    rig.logRow(5);
    rig.expectCovered();
    final covered = rig.marks;

    await rig.uncover();
    await rig.expectMarkingWorks(6);

    expect(covered, [4], reason: rig.trace);
  });

  testWidgets('CI-02 long chat, covered, all pages built again: not marked', (
    tester,
  ) async {
    final rig = await _open(tester, messages: _long);
    await rig.cover();
    rig.setHistory(41);
    await tester.pump();
    await tester.pump();
    rig.logRow(41);
    final beforeThird = rig.marks;
    final builds = rig.chatPageBuilds;

    await rig.pushThird();
    await rig.quiet();
    expect(rig.chatPageBuilds, greaterThan(builds));
    rig.logRow(41);
    rig.expectLaidOutUnderCover('Message 41');
    final underThird = rig.marks;

    await rig.pop();
    rig.expectCovered();
    final underInfo = rig.marks;

    await rig.uncover();
    rig.expectSeen('Message 41');
    expect(rig.marks.last, 41, reason: 'positive control\n${rig.trace}');

    expect(beforeThird, [40], reason: rig.trace);
    expect(underThird, [40], reason: rig.trace);
    expect(underInfo, [40], reason: rig.trace);
  });

  // At 100 ms the 300 ms timer ends while the page still moves (450 ms); at
  // 300 ms it ends when the chat is completely hidden.
  for (final size in [_long, _short]) {
    for (final arrival in [100, 300]) {
      testWidgets(
        'CI-03 ${size == _long ? 'long' : 'short'} chat, a message arrives '
        '$arrival ms into the slide: not marked',
        (tester) async {
          final next = size + 1;
          final rig = await _open(tester, messages: size, lastRead: size);
          rig.push(_info);
          await tester.pump();
          await tester.pump(Duration(milliseconds: arrival));
          expect(find.text('cover'), findsOneWidget);
          expect(find.byType(ConversationScreen), findsOneWidget);

          rig.setHistory(next);
          await tester.pump();
          await tester.pump();
          expect(find.text('Message $next'), findsOneWidget);
          expect(find.byType(ConversationScreen), findsOneWidget);
          rig.log('Message $next laid out');
          rig.logSlide();

          await tester.pump(const Duration(milliseconds: 300));
          await tester.pumpAndSettle();
          await rig.quiet();
          rig.expectCovered();
          final covered = rig.marks;

          await rig.uncover();
          rig.expectSeen('Message $next');
          final returned = rig.marks;
          await rig.expectMarkingWorks(next + 1);

          expect(covered, [size], reason: rig.trace);
          expect(returned, [size, next], reason: rig.trace);
        },
      );
    }
  }

  testWidgets('CI-04 the 300 ms timer runs when the page opens: not marked', (
    tester,
  ) async {
    final rig = await _pumpAt(tester, _chat, messages: _short, lastRead: 2);
    for (var frame = 0; frame < 3; frame += 1) {
      await tester.pump();
    }
    rig.expectSeen('Message 4');
    rig.expectShort();
    expect(rig.marks, isEmpty);
    rig.log('Message 4 laid out');

    await tester.pump(const Duration(milliseconds: 100));
    expect(rig.marks, isEmpty);
    rig.push(_info);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
    await tester.pumpAndSettle();
    await rig.quiet();
    rig.expectCovered();
    final covered = rig.marks;

    await rig.uncover();
    rig.expectSeen('Message 4');
    expect(rig.marks, [4], reason: 'positive control\n${rig.trace}');

    expect(covered, isEmpty, reason: rig.trace);
  });

  // The same steps without the page: the timer of CI-04 really was running.
  testWidgets('CI-04 control: without a page the timer marks after 300 ms', (
    tester,
  ) async {
    final rig = await _pumpAt(tester, _chat, messages: _short, lastRead: 2);
    for (var frame = 0; frame < 3; frame += 1) {
      await tester.pump();
    }
    await tester.pump(const Duration(milliseconds: 100));
    expect(rig.marks, isEmpty);
    await tester.pump(const Duration(milliseconds: 200));
    expect(rig.marks, [4], reason: rig.trace);
  });

  testWidgets('CI-05 a send that ends under the page marks nothing below', (
    tester,
  ) async {
    final rig = await _open(tester, messages: _long);
    await tester.drag(find.byType(ListView), const Offset(0, 900));
    await tester.pumpAndSettle();
    rig.setHistory(42);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    expect(find.text('Message 41'), findsNothing);
    expect(find.text('Message 42'), findsNothing);
    expect(find.text('2'), findsOneWidget);
    expect(rig.position.pixels, greaterThan(500));
    expect(rig.marks, [40], reason: rig.trace);

    final gate = rig.repository.sendGate = Completer<void>();
    await tester.enterText(find.widgetWithText(TextField, 'Message'), 'Hi');
    await tester.pump();
    await tester.tap(find.byTooltip('Send'));
    await tester.pump();
    expect(rig.repository.sentTexts, ['Hi']);
    expect(rig.position.pixels, greaterThan(500));

    await rig.cover();
    expect(rig.marks, [40], reason: rig.trace);
    rig.log('send finishes');
    gate.complete();
    await tester.pumpAndSettle();
    await rig.quiet();
    rig.expectCovered();
    rig.log('offset ${rig.position.pixels}');
    final covered = rig.marks;

    await rig.uncover();
    rig.expectSeen('Hi');
    rig.expectSeen('Message 42');
    expect(rig.marks.last, 42, reason: 'positive control\n${rig.trace}');

    expect(covered, [40], reason: rig.trace);
  });

  testWidgets('CI-06 short chat, built again, one more message: not marked', (
    tester,
  ) async {
    final rig = await _open(tester, messages: _short, lastRead: _short);
    await rig.cover();
    rig.setHistory(5);
    await tester.pump();
    final builds = rig.chatPageBuilds;
    await rig.pushThird();
    expect(rig.chatPageBuilds, greaterThan(builds));
    rig.expectLaidOutUnderCover('Message 5');
    rig.setHistory(6);
    await rig.quiet();
    rig.expectCovered('third');
    final covered = rig.marks;

    await rig.pop();
    rig.expectCovered();
    final underInfo = rig.marks;
    await rig.uncover();
    rig.expectSeen('Message 6');
    rig.expectShort();
    final returned = rig.marks;
    await rig.expectMarkingWorks(7);

    expect(covered, [4], reason: rig.trace);
    expect(underInfo, [4], reason: rig.trace);
    expect(returned, [4, 6], reason: rig.trace);
  });

  testWidgets('CI-08 short chat: a message seen after coming back is marked', (
    tester,
  ) async {
    final rig = await _open(tester, messages: _short, lastRead: _short);
    await rig.cover();
    rig.setHistory(5);
    await rig.quiet();
    rig.logRow(5);
    rig.expectCovered();
    final covered = rig.marks;

    await rig.uncover();
    rig.expectSeen('Message 5');
    rig.expectShort();
    rig.logRow(5);
    // Time alone, without any input, is allowed to repair it.
    await tester.pump(const Duration(seconds: 5));
    final returned = rig.marks;
    await rig.expectMarkingWorks(6);

    expect(covered, [4], reason: rig.trace);
    expect(returned, [4, 5], reason: rig.trace);
  });

  // T1 section 1: "background and back does not help either".
  testWidgets('CI-08 then background and foreground: the message is marked', (
    tester,
  ) async {
    final rig = await _open(tester, messages: _short, lastRead: _short);
    await rig.cover();
    rig.setHistory(5);
    await rig.quiet();
    await rig.uncover();
    rig.toBackground();
    await tester.pump(const Duration(seconds: 1));
    rig.toForeground();
    await rig.quiet();
    rig.expectSeen('Message 5');
    rig.expectShort();
    final returned = rig.marks;
    await rig.expectMarkingWorks(6);

    expect(returned, [4, 5], reason: rig.trace);
  });

  // The same steps in a chat that scrolls, which T1 expects to repair itself.
  testWidgets('CI-08 long chat: a message seen after coming back is marked', (
    tester,
  ) async {
    final rig = await _open(tester, messages: _long, lastRead: _long);
    await rig.cover();
    rig.setHistory(41);
    await rig.quiet();
    rig.expectCovered();
    final covered = rig.marks;
    await rig.uncover();
    rig.expectSeen('Message 41');

    expect(covered, [40], reason: rig.trace);
    expect(rig.marks, [40, 41], reason: rig.trace);
  });

  testWidgets('CI-09 background and foreground while covered', (tester) async {
    final rig = await _open(tester, messages: _short, lastRead: _short);
    await rig.cover();
    rig.toBackground();
    await tester.pump();
    rig.setHistory(5);
    await tester.pump();
    rig.toForeground();
    await rig.quiet();
    rig.expectCovered();
    final covered = rig.marks;

    await rig.uncover();
    rig.expectSeen('Message 5');
    rig.expectShort();
    final returned = rig.marks;
    await rig.expectMarkingWorks(6);

    expect(covered, [4], reason: rig.trace);
    expect(returned, [4, 5], reason: rig.trace);
  });

  testWidgets('CI-10 a cancelled back gesture marks nothing', (tester) async {
    final rig = await _open(tester, messages: _long);
    await rig.cover();
    rig.setHistory(41);
    await rig.quiet();
    rig.expectCovered();
    final before = rig.marks;

    await rig.backGesture('startBackGesture', 0);
    await tester.pump();
    await rig.backGesture('updateBackGestureProgress', 0.3);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
    // Both pages are on stage: the gesture really is under way.
    expect(find.text('cover'), findsOneWidget, reason: rig.trace);
    expect(find.byType(ConversationScreen), findsOneWidget, reason: rig.trace);
    expect(find.text('Message 41'), findsOneWidget, reason: rig.trace);
    final during = rig.marks;

    await rig.backGesture('cancelBackGesture');
    await tester.pumpAndSettle();
    await rig.quiet();
    rig.expectCovered();
    final cancelled = rig.marks;

    await rig.uncover();
    rig.expectSeen('Message 41');
    expect(rig.marks.last, 41, reason: 'positive control\n${rig.trace}');

    expect(before, [40], reason: rig.trace);
    expect(during, [40], reason: rig.trace);
    expect(cancelled, [40], reason: rig.trace);
  });

  // A router with the refresh wiring of `appRouterProvider`. `busy` changes
  // nothing that the chat shows, so it is the router refresh alone.
  final changes = <String, SessionState Function(SessionState)>{
    'credentials not saved': (state) =>
        state.copyWith(credentialsUnsaved: true),
    'busy': (state) => state.copyWith(busy: true),
  };
  for (final size in [_long, _short]) {
    for (final MapEntry(key: name, value: update) in changes.entries) {
      testWidgets(
        'CI-19 ${size == _long ? 'long' : 'short'} chat, covered, the router '
        'refreshes ($name): not marked',
        (tester) async {
          final next = size + 1;
          final rig = await _open(tester, messages: size, lastRead: size);
          await rig.cover();
          rig.setHistory(next);
          await rig.quiet();
          rig.logRow(next);
          final before = rig.marks;
          final redirects = rig.redirects;
          final builds = rig.chatPageBuilds;

          rig.log('session: $name');
          (rig.container.read(
            sessionControllerProvider.notifier,
          ) as _TestSession).change(update);
          await tester.pumpAndSettle();
          await rig.quiet();
          rig.expectCovered();
          expect(rig.redirects, greaterThan(redirects));
          rig.logRow(next);
          rig.log('chat page built ${rig.chatPageBuilds - builds} more times');
          final refreshed = rig.marks;

          await rig.uncover();
          rig.expectSeen('Message $next');
          await rig.expectMarkingWorks(next + 1);

          expect(before, [size], reason: rig.trace);
          expect(refreshed, [size], reason: rig.trace);
        },
      );
    }
  }

  // The real app, its real router and the real page.
  for (final size in [_long, _short]) {
    testWidgets('CI-19 real appRouterProvider, '
        '${size == _long ? 'long' : 'short'} chat, credentials not saved: '
        'not marked', (tester) async {
      final next = size + 1;
      final repository = _repository(size, size);
      final rig = _Rig(tester, repository);
      rig.container = ProviderContainer(
        overrides: [
          chatRepositoryProvider.overrideWithValue(repository),
          savedMessagesRepositoryProvider.overrideWithValue(
            FakeSavedMessagesRepository(),
          ),
          sessionControllerProvider.overrideWith(_TestSession.new),
        ],
      );
      addTearDown(rig.container.dispose);
      rig.router = rig.container.read(appRouterProvider);
      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: rig.container,
          child: const RelayApp(),
        ),
      );
      await _openChat(rig, size);

      await rig.openInfo();
      rig.setHistory(next);
      await rig.quiet();
      rig.logRow(next);
      final before = rig.marks;

      rig.log('session: credentials not saved');
      (rig.container.read(sessionControllerProvider.notifier) as _TestSession)
          .change((state) => state.copyWith(credentialsUnsaved: true));
      await tester.pumpAndSettle();
      await rig.quiet();
      expect(find.byType(ChatInfoScreen), findsOneWidget);
      expect(find.byType(ConversationScreen), findsNothing);
      rig.logRow(next);
      final refreshed = rig.marks;

      await rig.pop();
      expect(find.byType(ChatInfoScreen), findsNothing);
      rig.expectSeen('Message $next');
      await rig.expectMarkingWorks(next + 1);

      expect(before, [size], reason: rig.trace);
      expect(refreshed, [size], reason: rig.trace);
    });
  }

  testWidgets('CI-11 long chat: a message under the page is marked once', (
    tester,
  ) async {
    final rig = await _open(tester, messages: _long, lastRead: _long);
    await rig.cover();
    rig.setHistory(41);
    await rig.quiet();
    rig.expectCovered();
    await rig.uncover();
    rig.expectSeen('Message 41');
    await rig.quiet();

    expect(rig.marks, [40, 41], reason: rig.trace);
  });

  testWidgets('CI-12 the message options sheet does not cover the chat', (
    tester,
  ) async {
    final rig = await _open(tester, messages: _short, lastRead: _short);
    await tester.longPress(find.text('Message 4'));
    await tester.pumpAndSettle();
    expect(find.text('Copy text'), findsOneWidget);
    rig.setHistory(5);
    await rig.quiet();

    expect(find.text('Copy text'), findsOneWidget);
    expect(find.text('Message 5'), findsOneWidget);
    expect(rig.marks, [4, 5], reason: rig.trace);
  });

  testWidgets('CI-13 the delete dialog does not cover the chat', (
    tester,
  ) async {
    final rig = await _open(tester, messages: _short, lastRead: _short);
    final failed = message(
      id: 'failed',
      text: 'Not out',
      status: ChatMessageStatus.failed,
      at: _sentAt(5),
    );
    rig.repository.setMessages('c-1', [failed, ..._history(4)]);
    await tester.pumpAndSettle();
    await tester.longPress(find.text('Not out'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Delete'));
    await tester.pumpAndSettle();
    expect(find.text('Delete this message?'), findsOneWidget);
    expect(rig.marks, [4], reason: rig.trace);
    rig.repository.setMessages('c-1', [failed, ..._history(5)]);
    await rig.quiet();

    expect(find.text('Delete this message?'), findsOneWidget);
    expect(find.text('Message 5'), findsOneWidget);
    expect(rig.marks, [4, 5], reason: rig.trace);
  });

  testWidgets('CI-14 the chat options do not cover the chat', (tester) async {
    final rig = await _open(tester, messages: _short, lastRead: _short);
    await tester.tap(find.byTooltip('More chat options'));
    await tester.pumpAndSettle();
    expect(find.text('Chat options'), findsOneWidget);
    rig.setHistory(5);
    await rig.quiet();
    expect(find.text('Chat options'), findsOneWidget);
    expect(find.text('Message 5'), findsOneWidget);
    expect(rig.marks, [4, 5], reason: rig.trace);
  });

  testWidgets('CI-15 scrolled up and covered: two messages stay unread', (
    tester,
  ) async {
    final rig = await _open(tester, messages: _long);
    await tester.drag(find.byType(ListView), const Offset(0, 900));
    await tester.pumpAndSettle();
    expect(rig.position.pixels, greaterThan(500));
    final reading = rig.readingPlace();
    await rig.cover();
    rig.setHistory(42);
    await rig.quiet();
    rig.expectCovered();

    await rig.uncover();
    await rig.quiet();
    expect(rig.marks, [40], reason: rig.trace);
    rig.expectReadingPlace(reading);
    expect(
      find.descendant(of: find.byType(RelayBadge), matching: find.text('2')),
      findsOneWidget,
    );

    await tester.tap(find.byTooltip('Jump to latest'));
    await tester.pumpAndSettle();
    await rig.quiet();
    expect(rig.marks.last, 42, reason: 'positive control\n${rig.trace}');
  });

  testWidgets('CI-16 two pages over the chat: closing one is not enough', (
    tester,
  ) async {
    final rig = await _open(tester, messages: _short, lastRead: _short);
    await rig.cover();
    await rig.pushThird();
    rig.setHistory(5);
    await rig.quiet();
    await rig.pop();
    await rig.quiet();
    rig.expectCovered();
    final underInfo = rig.marks;
    await rig.uncover();
    rig.expectSeen('Message 5');

    expect(underInfo, [4], reason: rig.trace);
    expect(rig.marks, [4, 5], reason: rig.trace);
  });

  for (final size in [_long, _short]) {
    testWidgets('CI-17 ${size == _long ? 'long' : 'short'} chat, nothing new: '
        'coming back marks nothing again', (tester) async {
      final rig = await _open(tester, messages: size);
      await rig.cover();
      await rig.quiet();
      await rig.uncover();
      await rig.quiet();
      expect(rig.marks, [size], reason: rig.trace);
      await rig.expectMarkingWorks(size + 1);
    });
  }

  testWidgets('CI-18 a page opened directly: the chat below marks nothing '
      'until it is seen', (tester) async {
    final rig = await _pumpAt(tester, _info, messages: _short, lastRead: 2);
    await tester.pumpAndSettle();
    await rig.quiet();
    rig.expectCovered();
    final covered = rig.marks;
    expect(tester.takeException(), isNull);

    await rig.uncover();
    rig.expectSeen('Message 4');

    expect(covered, isEmpty, reason: rig.trace);
    expect(rig.marks, [4], reason: rig.trace);
  });

  testWidgets('a page opened directly, back gesture cancelled: not marked', (
    tester,
  ) async {
    final rig = await _pumpAt(tester, _info, messages: _short, lastRead: 2);
    await tester.pumpAndSettle();
    rig.expectCovered();
    await rig.backGesture('startBackGesture', 0);
    await tester.pump();
    await rig.backGesture('updateBackGestureProgress', 0.3);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
    // The chat below was laid out for the first time, under the finger.
    expect(find.byType(ConversationScreen), findsOneWidget, reason: rig.trace);
    expect(find.text('Message 4'), findsOneWidget, reason: rig.trace);
    rig.setHistory(5);
    await rig.quiet();
    final during = rig.marks;
    await rig.backGesture('cancelBackGesture');
    await tester.pumpAndSettle();
    await rig.quiet();
    rig.expectCovered();
    final cancelled = rig.marks;

    await rig.uncover();
    rig.expectSeen('Message 5');

    expect(during, isEmpty, reason: rig.trace);
    expect(cancelled, isEmpty, reason: rig.trace);
    expect(rig.marks, [5], reason: rig.trace);
  });

  testWidgets('a back gesture dragged to the end marks nothing before the '
      'page has gone', (tester) async {
    final rig = await _open(tester, messages: _long);
    await rig.cover();
    await rig.backGesture('startBackGesture', 0);
    await tester.pump();
    await rig.backGesture('updateBackGestureProgress', 0.5);
    await tester.pump();
    await rig.backGesture('updateBackGestureProgress', 1);
    await tester.pump();
    rig.setHistory(41);
    await rig.quiet();
    expect(find.text('cover', skipOffstage: false), findsOneWidget);
    expect(find.text('Message 41'), findsOneWidget, reason: rig.trace);
    final held = rig.marks;

    await rig.backGesture('commitBackGesture');
    await tester.pumpAndSettle();
    await tester.pump(const Duration(milliseconds: 400));
    expect(find.text('cover', skipOffstage: false), findsNothing);
    rig.expectSeen('Message 41');

    expect(held, [40], reason: rig.trace);
    expect(rig.marks, [40, 41], reason: rig.trace);
  });

  testWidgets('the page is removed while a sheet is open on it', (
    tester,
  ) async {
    final rig = await _pumpAt(tester, _chat, messages: _short, lastRead: 2);
    await tester.pumpAndSettle();
    await tester.pump(const Duration(milliseconds: 400));
    expect(rig.marks, [4]);
    await rig.cover();
    unawaited(
      showModalBottomSheet<void>(
        context: tester.element(find.text('cover')),
        builder: (context) => const Text('sheet'),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('sheet'), findsOneWidget);
    rig.setHistory(5);
    await rig.quiet();
    final covered = rig.marks;

    rig.log('go $_chat');
    rig.router.go(_chat);
    await tester.pumpAndSettle();
    await tester.pump(const Duration(milliseconds: 400));
    expect(find.text('sheet', skipOffstage: false), findsNothing);
    expect(find.text('cover', skipOffstage: false), findsNothing);
    rig.expectSeen('Message 5');

    expect(covered, [4], reason: rig.trace);
    expect(rig.marks, [4, 5], reason: rig.trace);
  });

  testWidgets('a page that is closing still covers the chat', (tester) async {
    final rig = await _open(tester, messages: _long, lastRead: _long);
    await rig.cover();
    rig.setHistory(41);
    await rig.quiet();
    rig.router.pop();
    await tester.pump();
    for (var frame = 0; frame < 8; frame += 1) {
      await tester.pump(const Duration(milliseconds: 50));
    }
    // 400 ms: longer than the 300 ms timer, shorter than the movement.
    expect(find.text('cover'), findsOneWidget, reason: rig.trace);
    expect(find.text('Message 41'), findsOneWidget, reason: rig.trace);
    final closing = rig.marks;
    await tester.pumpAndSettle();
    await tester.pump(const Duration(milliseconds: 400));
    rig.expectSeen('Message 41');

    expect(closing, [40], reason: rig.trace);
    expect(rig.marks, [40, 41], reason: rig.trace);
  });

  testWidgets('a second page opens while the first is closing: not marked', (
    tester,
  ) async {
    final rig = await _open(tester, messages: _short, lastRead: _short);
    await rig.cover();
    rig.router.pop();
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    rig.setHistory(5);
    await tester.pump();
    await tester.pump();
    expect(find.text('Message 5'), findsOneWidget, reason: rig.trace);
    await rig.pushThird();
    await rig.quiet();
    rig.expectCovered('third');
    final covered = rig.marks;
    await rig.uncover();
    rig.expectSeen('Message 5');

    expect(covered, [4], reason: rig.trace);
    expect(rig.marks, [4, 5], reason: rig.trace);
  });

  testWidgets('a page replaced by another keeps the chat covered', (
    tester,
  ) async {
    final rig = await _open(tester, messages: _long);
    await rig.cover();
    rig.log('replace with $_third');
    unawaited(rig.router.pushReplacement<void>(_third));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    // Both pages are there: the old one waits for the new one.
    expect(find.text('cover', skipOffstage: false), findsOneWidget);
    expect(find.text('third', skipOffstage: false), findsOneWidget);
    rig.setHistory(41);
    await tester.pumpAndSettle();
    await rig.quiet();
    rig.expectCovered('third');
    expect(find.text('cover', skipOffstage: false), findsNothing);
    final covered = rig.marks;
    await rig.uncover();
    rig.expectSeen('Message 41');

    expect(covered, [40], reason: rig.trace);
    expect(rig.marks, [40, 41], reason: rig.trace);
  });

  testWidgets('another chat opened while a page is closing marks in the end', (
    tester,
  ) async {
    final rig = await _open(tester, messages: _short, lastRead: _short);
    rig.addOtherChat(3);
    await rig.cover();
    rig.router.pop();
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    rig.setHistory(5);
    rig.push(_otherChat);
    await tester.pumpAndSettle();
    await rig.quiet();
    expect(find.text('cover', skipOffstage: false), findsNothing);
    expect(find.text('Other 3').hitTestable(), findsOneWidget);
    final other = rig.marksOf('c-2');
    final covered = rig.marks;
    await rig.uncover();
    rig.expectSeen('Message 5');

    expect(other, [3], reason: rig.trace);
    expect(covered, [4], reason: rig.trace);
    expect(rig.marks, [4, 5], reason: rig.trace);
  });

  testWidgets('the page closes in the background: marked once in front', (
    tester,
  ) async {
    final rig = await _open(tester, messages: _short, lastRead: _short);
    await rig.cover();
    rig.toBackground();
    await tester.pump();
    rig.setHistory(5);
    rig.router.pop();
    await rig.quiet();
    final background = rig.marks;
    rig.toForeground();
    await tester.pumpAndSettle();
    await rig.quiet();
    expect(find.text('cover', skipOffstage: false), findsNothing);
    rig.expectSeen('Message 5');

    expect(background, [4], reason: rig.trace);
    expect(rig.marks, [4, 5], reason: rig.trace);
  });

  for (final page in [_info, _instant]) {
    testWidgets(
      'without movement (${page == _info ? 'reduced motion' : 'page without '
                'transition'}): the same rule',
      (tester) async {
        if (page == _info) {
          tester.platformDispatcher.accessibilityFeaturesTestValue =
              const FakeAccessibilityFeatures(disableAnimations: true);
          addTearDown(
            tester.platformDispatcher.clearAccessibilityFeaturesTestValue,
          );
        }
        final rig = await _open(tester, messages: _short, lastRead: _short);
        rig.push(page);
        await tester.pump();
        await tester.pump(const Duration(milliseconds: 100));
        rig.expectCovered();
        rig.setHistory(5);
        await rig.quiet();
        final covered = rig.marks;
        await rig.uncover();
        rig.expectSeen('Message 5');
        rig.expectShort();

        expect(covered, [4], reason: rig.trace);
        expect(rig.marks, [4, 5], reason: rig.trace);
      },
    );
  }

  testWidgets('two copies of one chat: only the uncovered one reports', (
    tester,
  ) async {
    final rig = await _open(tester, messages: _long, lastRead: _long);
    await tester.drag(find.byType(ListView), const Offset(0, 900));
    await tester.pumpAndSettle();
    rig.push(_chat);
    await tester.pumpAndSettle();
    expect(
      find.byType(ConversationScreen, skipOffstage: false),
      findsNWidgets(2),
    );
    // The lower copy is scrolled up, the upper one shows the newest message.
    rig.setHistory(41);
    await rig.quiet();
    expect(find.text('Message 41').hitTestable(), findsOneWidget);
    final upper = rig.marks;

    // Under a page neither copy reports.
    await rig.pushOver(_info);
    rig.setHistory(42);
    await rig.quiet();
    final covered = rig.marks;
    await rig.pop();
    expect(find.text('Message 42').hitTestable(), findsOneWidget);
    final returned = rig.marks;

    await rig.uncover();
    rig.setHistory(43);
    await rig.quiet();
    expect(find.text('Message 43'), findsNothing);
    final scrolledUp = rig.marks;
    await tester.tap(find.byTooltip('Jump to latest'));
    await tester.pumpAndSettle();
    await rig.quiet();
    rig.expectSeen('Message 43');

    expect(upper, [40, 41], reason: rig.trace);
    expect(covered, [40, 41], reason: rig.trace);
    expect(returned, [40, 41, 42], reason: rig.trace);
    expect(scrolledUp, [40, 41, 42], reason: rig.trace);
    expect(rig.marks, [40, 41, 42, 43], reason: rig.trace);
  });

  testWidgets('a closed copy leaves the gate of the other open', (
    tester,
  ) async {
    final rig = await _open(tester, messages: _short, lastRead: _short);
    rig.push(_chat);
    await tester.pumpAndSettle();
    rig.setHistory(5);
    await rig.quiet();
    expect(rig.marks, [4, 5], reason: rig.trace);
    await rig.uncover();
    await rig.expectMarkingWorks(6);
    expect(rig.marks, [4, 5, 6], reason: rig.trace);
  });

  testWidgets('a navigator that is built anew keeps the rule', (tester) async {
    final rig = await _open(tester, messages: _short, lastRead: _short);
    await rig.cover();
    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(_app(rig));
    await tester.pumpAndSettle();
    rig.expectCovered();
    rig.setHistory(5);
    await rig.quiet();
    final covered = rig.marks;
    await rig.uncover();
    rig.expectSeen('Message 5');

    expect(covered, [4], reason: rig.trace);
    expect(rig.marks, [4, 5], reason: rig.trace);
  });

  // The app's own router, wiring and info page.
  group('CI-20 real appRouterProvider:', () {
    testWidgets('CI-02 pages over the chat are built again', (tester) async {
      final rig = await _openApp(tester, messages: _long);
      await rig.openInfo();
      rig.setHistory(41);
      await tester.pump();
      await rig.pushOver(AppRoutes.newChat);
      expect(find.byType(NewChatScreen), findsOneWidget);
      await rig.quiet();
      rig.expectLaidOutUnderCover('Message 41');
      await rig.pop();
      expect(find.byType(ChatInfoScreen), findsOneWidget);
      final covered = rig.marks;
      await rig.pop();
      rig.expectSeen('Message 41');

      expect(covered, [40], reason: rig.trace);
      expect(rig.marks, [40, 41], reason: rig.trace);
    });

    testWidgets('CI-03 a message arrives while the page slides in', (
      tester,
    ) async {
      final rig = await _openApp(tester, messages: _long);
      await tester.tap(find.bySemanticsLabel('Chat info for @alice'));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 100));
      rig.setHistory(41);
      await tester.pump();
      await tester.pump();
      expect(find.byType(ChatInfoScreen), findsOneWidget);
      expect(find.text('Message 41'), findsOneWidget);
      await tester.pumpAndSettle();
      await rig.quiet();
      final covered = rig.marks;
      await rig.pop();
      rig.expectSeen('Message 41');

      expect(covered, [40], reason: rig.trace);
      expect(rig.marks, [40, 41], reason: rig.trace);
    });

    testWidgets('CI-08 short chat: seen after coming back means read', (
      tester,
    ) async {
      final rig = await _openApp(tester, messages: _short);
      await rig.openInfo();
      rig.setHistory(5);
      await rig.quiet();
      final covered = rig.marks;
      await rig.pop();
      rig.expectSeen('Message 5');
      rig.expectShort();

      expect(covered, [4], reason: rig.trace);
      expect(rig.marks, [4, 5], reason: rig.trace);
    });
  });

  testWidgets('from one chat to another: neither state nor text moves along', (
    tester,
  ) async {
    final rig = await _openApp(tester, messages: _short);
    rig.addOtherChat(3);
    rig.router.go(_chat);
    await tester.pumpAndSettle();
    final field = find.descendant(
      of: find.byType(ConversationScreen),
      matching: find.byType(TextField),
    );
    await tester.enterText(field, 'Only for alice');
    await tester.pump();
    final first = tester.state(find.byType(ConversationScreen));

    rig.router.go(_otherChat);
    await tester.pumpAndSettle();
    await rig.quiet();
    expect(find.text('Other 3').hitTestable(), findsOneWidget);
    expect(tester.widget<TextField>(field).controller!.text, isEmpty);
    expect(rig.marksOf('c-2'), [3], reason: rig.trace);
    expect(tester.state(find.byType(ConversationScreen)), isNot(same(first)));

    rig.router.go(_chat);
    await tester.pumpAndSettle();
    expect(tester.widget<TextField>(field).controller!.text, 'Only for alice');
  });

  // Both accounts have the chat; the second one has read 28 of 30.
  group('another account signs in:', () {
    Future<(_Rig, _LoggingChatRepository)> open(WidgetTester tester) async {
      final second = _repository(30, 28);
      final rig = await _openApp(
        tester,
        messages: _long,
        secondAccount: second,
        beforeOpen: (repository) =>
            repository.markReadGates[_long] = Completer<void>(),
      );
      expect(find.text('New messages'), findsNothing);
      return (rig, second);
    }

    List<int> marksOf(_LoggingChatRepository repository) => [
      for (final mark in repository.markedRead) mark.upTo,
    ];

    testWidgets('while the chat is open, nothing of the old state is used', (
      tester,
    ) async {
      final (rig, second) = await open(tester);
      rig.setHistory(41);
      await tester.pump();
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.text('Message 41'), findsOneWidget);
      expect(rig.marks, [40], reason: rig.trace);

      rig.signIn('user-2');
      // Without a frame in between, as when the phone is busy.
      await tester.binding.delayed(const Duration(milliseconds: 400));
      expect(rig.marks, [40], reason: rig.trace);
      expect(marksOf(second), isEmpty, reason: rig.trace);
      // The old account's running mark ends late.
      rig.repository.markReadGates[_long]!.complete();
      await tester.pumpAndSettle();
      await rig.quiet();
      rig.expectSeen('Message 30');

      expect(rig.marks, [40], reason: rig.trace);
      expect(marksOf(second), [30], reason: rig.trace);
      // The divider follows the new account's read position.
      expect(find.text('New messages'), findsOneWidget);
    });

    testWidgets('while the chat is covered, it stays covered', (tester) async {
      final (rig, second) = await open(tester);
      await rig.openInfo();
      rig.setHistory(41);
      await rig.quiet();
      rig.signIn('user-2');
      await tester.pumpAndSettle();
      await rig.quiet();
      expect(find.byType(ChatInfoScreen), findsOneWidget);
      final covered = marksOf(second);
      await rig.pop();
      rig.expectSeen('Message 30');

      expect(covered, isEmpty, reason: rig.trace);
      expect(rig.marks, [40], reason: rig.trace);
      expect(marksOf(second), [30], reason: rig.trace);
    });

    // Both accounts have a chat with this id, with different people in it.
    for (final page in [false, true]) {
      for (final broken in [false, true]) {
        testWidgets(
          'CI-101 ${page ? 'the page' : 'the header'} never shows '
          'the old name${broken ? ', also when the new one is unreadable' : ''}',
          (tester) async {
            final (rig, second) = await open(tester);
            second.conversations = [conversation(peerHandle: 'carol')];
            final gate = second.summaryGate = Completer<void>();
            if (broken) {
              second.summaryFailure = const RelayFailure(
                RelayErrorCode.storage,
              );
            }
            if (page) await rig.openInfo();
            expect(find.text('@alice'), findsOneWidget);

            rig.signIn('user-2');
            await tester.pump();
            expect(find.text('@alice'), findsNothing);
            expect(find.text('Copy username'), findsNothing);
            expect(find.byTooltip('More chat options'), findsNothing);
            expect(
              find.text('Loading chat info…'),
              page ? findsOneWidget : findsNothing,
            );
            gate.complete();
            for (var frame = 0; frame < 5; frame += 1) {
              await tester.pump();
              expect(find.text('@alice'), findsNothing);
            }
            expect(find.text('@carol'), broken ? findsNothing : findsOneWidget);
            if (page && broken) {
              expect(find.text("Couldn't load chat info."), findsOneWidget);
            }
            rig.repository.markReadGates[_long]!.complete();
            await tester.pumpAndSettle();
            await rig.quiet();
          },
        );
      }
    }

    // The copy belongs to the account that is signed in when it is chosen.
    for (final page in [false, true]) {
      for (final (name, frame, broken, copies, notice) in [
        ('at once', false, false, <String>[], "Couldn't copy username."),
        ('later', true, false, ['carol'], 'Username copied.'),
        (
          'later, when the new chat is unreadable',
          true,
          true,
          <String>[],
          "Couldn't copy username.",
        ),
      ]) {
        // The page then has nothing to copy; CI-101 above covers it.
        if (page && broken) continue;
        testWidgets(
          'CI-101 Copy username ${page ? 'on the page' : 'in the open options'} '
          'never copies the old name: tapped $name',
          (tester) async {
            final (rig, second) = await open(tester);
            final copied = captureClipboard(tester);
            second.conversations = [conversation(peerHandle: 'carol')];
            if (broken) {
              second.summaryFailure = const RelayFailure(
                RelayErrorCode.storage,
              );
            }
            if (page) {
              await rig.openInfo();
            } else {
              await tester.tap(find.byTooltip('More chat options'));
              await tester.pumpAndSettle();
            }

            rig.signIn('user-2');
            if (frame) await tester.pumpAndSettle();
            await tester.tap(find.text('Copy username'));
            await tester.pumpAndSettle();

            expect(copied, copies);
            expect(find.text(notice), findsOneWidget);
            expect(find.text('Chat options'), findsNothing);
            rig.repository.markReadGates[_long]!.complete();
            await tester.pumpAndSettle();
            await rig.quiet();
          },
        );
      }
    }
  });

  group('reading in the open chat:', () {
    for (final (name, text, mine, count, keyboard) in [
      ('short message', 'A short arrival', false, 1, false),
      (
        'screen-high message',
        List.filled(45, 'A long arrival').join('\n'),
        false,
        1,
        false,
      ),
      ('message from another device', 'Another device', true, 1, false),
      ('three messages at once', 'Several arrivals', false, 3, false),
      ('message with keyboard open', 'Keyboard arrival', false, 1, true),
    ]) {
      testWidgets('$name keeps the reading place', (tester) async {
        final rig = await _openApp(tester, messages: _long);
        if (keyboard) {
          tester.view.viewInsets = const FakeViewPadding(bottom: 250);
          addTearDown(tester.view.resetViewInsets);
          await tester.pumpAndSettle();
        }
        await tester.drag(rig._list, const Offset(0, 900));
        await tester.pumpAndSettle();
        final reading = rig.readingPlace();
        rig.repository.setMessages('c-1', [
          for (var sequence = _long + count; sequence > _long; sequence--)
            message(
              id: 'm-$sequence',
              mine: mine,
              text: '$text $sequence',
              sequence: sequence,
              at: _sentAt(sequence),
            ),
          ..._history(_long),
        ]);
        await tester.idle();
        await tester.pump();
        rig.expectReadingPlace(reading);
        await tester.pumpAndSettle();
        rig.expectReadingPlace(reading);
        await rig.quiet();
        expect(rig.marks, [_long], reason: rig.trace);
      });
    }

    testWidgets('two arrivals one frame apart keep the reading place', (
      tester,
    ) async {
      final rig = await _openApp(tester, messages: _long);
      await tester.drag(rig._list, const Offset(0, 900));
      await tester.pumpAndSettle();
      final reading = rig.readingPlace();
      rig.setHistory(_long + 1);
      await tester.idle();
      await tester.pump();
      rig.expectReadingPlace(reading);
      rig.setHistory(_long + 2);
      await tester.idle();
      await tester.pump();
      rig.expectReadingPlace(reading);
      await rig.quiet();
      expect(rig.marks, [_long], reason: rig.trace);
    });

    testWidgets('arrivals preserve the unread badge and read marks', (
      tester,
    ) async {
      final rig = await _openApp(tester, messages: _long);
      await tester.drag(rig._list, const Offset(0, 900));
      await tester.pumpAndSettle();
      final reading = rig.readingPlace();
      rig.setHistory(_long + 2);
      await tester.idle();
      await tester.pump();
      rig.expectReadingPlace(reading);
      expect(
        find.descendant(of: find.byType(RelayBadge), matching: find.text('2')),
        findsOneWidget,
      );
      await rig.quiet();
      expect(rig.marks, [_long], reason: rig.trace);
      expect(
        find.descendant(of: find.byType(RelayBadge), matching: find.text('2')),
        findsOneWidget,
      );
    });

    testWidgets('a shrinking row cannot clear the badge or mark read', (
      tester,
    ) async {
      final rig = await _openApp(tester, messages: _long);
      await tester.drag(rig._list, const Offset(0, 900));
      await tester.pumpAndSettle();
      rig.setHistory(_long + 1);
      await tester.idle();
      await tester.pump();
      // Leave enough room to preserve the anchor after the newest row vanishes.
      rig.position.jumpTo(90);
      await tester.pump();
      expect(rig.position.pixels, greaterThan(48));
      final reading = rig.readingPlace();
      expect(reading.$1, 'Message 40');
      expect(
        rig.container.read(conversationControllerProvider('c-1')).newWhileAway,
        1,
      );
      rig.setHistory(_long);
      await tester.idle();
      await tester.pump();
      rig.expectReadingPlace(reading);
      expect(rig.position.pixels, lessThan(48));
      await rig.quiet();
      expect(rig.marks, [_long], reason: rig.trace);
      expect(
        rig.container.read(conversationControllerProvider('c-1')).newWhileAway,
        1,
      );
    });

    testWidgets('opening the keyboard after a correction keeps unread state', (
      tester,
    ) async {
      final rig = await _openApp(tester, messages: _long);
      await tester.drag(rig._list, const Offset(0, 900));
      await tester.pumpAndSettle();
      rig.setHistory(_long + 1);
      await tester.idle();
      await tester.pump();
      rig.position.jumpTo(90);
      await tester.pump();
      rig.setHistory(_long);
      await tester.idle();
      await tester.pump();
      expect(rig.position.pixels, greaterThan(0));
      expect(rig.position.pixels, lessThan(48));
      expect(
        rig.container.read(conversationControllerProvider('c-1')).newWhileAway,
        1,
      );

      tester.view.viewInsets = const FakeViewPadding(bottom: 250);
      addTearDown(tester.view.resetViewInsets);
      await tester.pumpAndSettle();
      await rig.quiet();
      expect(rig.marks, [_long], reason: rig.trace);
      expect(
        rig.container.read(conversationControllerProvider('c-1')).newWhileAway,
        1,
      );
      rig.setHistory(_long + 1);
      await rig.quiet();
      expect(rig.marks, [_long], reason: rig.trace);
      expect(
        rig.container.read(conversationControllerProvider('c-1')).newWhileAway,
        2,
      );
    });

    testWidgets('a correction past one viewport shows the jump button', (
      tester,
    ) async {
      final rig = await _openApp(tester, messages: _long);
      rig.position.jumpTo(120);
      await tester.pumpAndSettle();
      expect(rig.position.pixels, lessThan(rig.position.viewportDimension));
      expect(find.byTooltip('Jump to latest'), findsNothing);
      final reading = rig.readingPlace();
      rig.repository.setMessages('c-1', [
        message(
          id: 'm-${_long + 1}',
          mine: false,
          text: List.filled(45, 'A long arrival').join('\n'),
          sequence: _long + 1,
          at: _sentAt(_long + 1),
        ),
        ..._history(_long),
      ]);
      await tester.idle();
      await tester.pump();
      rig.expectReadingPlace(reading);
      expect(rig.position.pixels, greaterThan(rig.position.viewportDimension));
      await tester.pumpAndSettle();
      expect(find.byTooltip('Jump to latest'), findsOneWidget);
      expect(
        find.descendant(of: find.byType(RelayBadge), matching: find.text('1')),
        findsOneWidget,
      );
      await rig.quiet();
      expect(rig.marks, [_long], reason: rig.trace);
    });

    testWidgets('a correction to the end clears unread state and reads', (
      tester,
    ) async {
      final rig = await _openApp(tester, messages: _long);
      await tester.drag(rig._list, const Offset(0, 900));
      await tester.pumpAndSettle();
      rig.setHistory(_long + 1);
      await tester.idle();
      await tester.pump();
      // Message 41 is out of sight, but its row is higher than what is left
      // below: without it message 40 can't stay and the list ends at 0.
      rig.position.jumpTo(75);
      await tester.pump();
      expect(rig.readingPlace().$1, 'Message 40');
      expect(rig.position.pixels, greaterThan(48));
      expect(
        rig.container.read(conversationControllerProvider('c-1')).newWhileAway,
        1,
      );
      rig.setHistory(_long);
      await tester.idle();
      await tester.pump();
      expect(rig.position.pixels, rig.position.minScrollExtent);
      await tester.pumpAndSettle();
      expect(
        rig.container.read(conversationControllerProvider('c-1')).newWhileAway,
        0,
      );
      rig.setHistory(_long + 1);
      await rig.quiet();
      expect(rig.marks.last, _long + 1, reason: rig.trace);
    });

    testWidgets('safeguard: long arrival is taller than the viewport', (
      tester,
    ) async {
      final rig = await _openApp(tester, messages: _long);
      final text =
          '${List.filled(45, 'A long arrival').join('\n')} ${_long + 1}';
      rig.repository.setMessages('c-1', [
        message(
          id: 'm-${_long + 1}',
          mine: false,
          text: text,
          sequence: _long + 1,
          at: _sentAt(_long + 1),
        ),
        ..._history(_long),
      ]);
      await tester.pumpAndSettle();
      expect(
        tester.getSize(find.text(text)).height,
        greaterThan(tester.getSize(rig._list).height),
      );
    });

    testWidgets('an interrupted finger does not disable later restoration', (
      tester,
    ) async {
      final rig = await _openApp(tester, messages: _long);
      await tester.drag(rig._list, const Offset(0, 900));
      await tester.pumpAndSettle();
      final finger = await tester.startGesture(
        tester.getRect(rig._list).centerRight - const Offset(8, 0),
      );
      final start = rig.position.pixels;
      await finger.moveBy(const Offset(0, -60));
      expect(rig.position.pixels, isNot(start));
      expect(rig.position.isScrollingNotifier.value, isTrue);
      // No event tells that the finger is gone.
      rig.toBackground();
      expect(rig.position.isScrollingNotifier.value, isFalse);
      rig.toForeground();
      await tester.pumpAndSettle();
      final reading = rig.readingPlace();
      rig.setHistory(_long + 1);
      await tester.pumpAndSettle();
      rig.expectReadingPlace(reading);
      await finger.cancel();
    });

    testWidgets('a changed row and day line keep the reading place', (
      tester,
    ) async {
      final rig = await _openApp(tester, messages: _long);
      await tester.drag(rig._list, const Offset(0, 900));
      await tester.pumpAndSettle();
      final reading = rig.readingPlace();
      rig.repository.setMessages('c-1', [
        for (final item in _history(_long, dayBefore: 30))
          item.sequence == _long
              ? message(
                  id: item.id,
                  mine: false,
                  text: List.filled(20, 'Changed height').join('\n'),
                  sequence: item.sequence,
                  at: item.sentAt,
                )
              : item,
      ]);
      await tester.idle();
      await tester.pump();
      rig.expectReadingPlace(reading);
    });

    testWidgets('a finger takes over while the reading place is restored', (
      tester,
    ) async {
      final rig = await _openApp(tester, messages: _long);
      await tester.drag(rig._list, const Offset(0, 900));
      await tester.pumpAndSettle();
      final finger = await tester.startGesture(tester.getCenter(rig._list));
      await finger.moveBy(const Offset(0, -60));
      await tester.pump();
      // Dragging: a finger that only rests has a test of its own.
      expect(rig.position.isScrollingNotifier.value, isTrue);
      final before = rig.position.pixels;
      rig.setHistory(_long + 160);
      await tester.idle();
      await tester.pump();
      expect(rig.position.pixels, closeTo(before, 1));
      await finger.moveBy(const Offset(0, 100));
      await tester.pump();
      final position = rig.position.pixels;
      await tester.pump(const Duration(milliseconds: 100));
      expect(rig.position.pixels, closeTo(position, 1));
      await finger.up();
      await tester.pumpAndSettle();
    });

    // So many at once, after a reconnect, that one layout can't search them.
    for (final (name, scrolls, gone) in [
      ('ends at the same message', false, false),
      ('the person who scrolls wins', true, false),
      ('ends when the message is gone', false, true),
    ]) {
      testWidgets('more arrives than one layout searches: $name', (
        tester,
      ) async {
        final rig = await _openApp(tester, messages: _long);
        await tester.drag(rig._list, const Offset(0, 900));
        await tester.pumpAndSettle();
        final reading = rig.readingPlace();
        final before = rig.position.pixels;
        final loads = rig.repository.loadOlderCalls;
        rig.setHistory(_long + 160);
        await tester.idle();
        await tester.pump();
        await tester.pump();
        expect(rig.position.pixels, greaterThan(before));
        expect(find.text(reading.$1), findsNothing, reason: 'still looking');

        if (scrolls) {
          await tester.drag(rig._list, const Offset(0, 100));
          final own = rig.position.pixels;
          await tester.pumpAndSettle();
          expect(rig.position.pixels, closeTo(own, 1));
          expect(find.text(reading.$1), findsNothing);
        } else if (gone) {
          rig.repository.setMessages('c-1', [
            for (final item in _history(_long + 160))
              if (item.sequence! > _long) item,
          ]);
          await tester.pumpAndSettle();
          expect(rig.position.pixels, closeTo(before, 1));
        } else {
          await tester.pumpAndSettle();
          rig.expectReadingPlace(reading);
        }
        await rig.quiet();
        expect(rig.repository.loadOlderCalls, loads);
        expect(rig.marks, [_long], reason: rig.trace);
        expect(
          rig.container
              .read(conversationControllerProvider('c-1'))
              .newWhileAway,
          160,
        );
      });
    }

    for (final (name, messages, offset) in [
      ('near', _long, 900.0),
      ('far up', 300, 8000.0),
    ]) {
      testWidgets('a history that fails during the search only delays it: '
          '$name', (tester) async {
        final rig = await _openApp(tester, messages: messages);
        rig.position.jumpTo(offset);
        await tester.pumpAndSettle();
        final reading = rig.readingPlace();
        rig.setHistory(messages + 160);
        await tester.idle();
        await tester.pump();
        await tester.pump();
        expect(find.text(reading.$1), findsNothing, reason: 'still looking');
        rig.repository.historyFails = true;
        rig.setHistory(messages + 160);
        await tester.idle();
        await tester.pump();
        expect(rig._list, findsNothing);
        rig.repository.historyFails = false;
        rig.setHistory(messages + 160);
        await tester.pumpAndSettle();
        rig.expectReadingPlace(reading);
        await rig.quiet();
        expect(rig.marks, [messages], reason: rig.trace);
      });
    }

    testWidgets('the message being read gets higher: its lower edge stays', (
      tester,
    ) async {
      final rig = await _openApp(tester, messages: _long);
      await tester.drag(rig._list, const Offset(0, 900));
      await tester.pumpAndSettle();
      final name = rig.readingPlace().$1;
      final before = tester.getRect(find.text(name));
      rig.repository.setMessages('c-1', [
        for (final item in _history(_long + 1))
          item.text == name
              ? message(
                  id: item.id,
                  mine: false,
                  text: 'Grown\n\n$name',
                  sequence: item.sequence,
                  at: item.sentAt,
                )
              : item,
      ]);
      await tester.idle();
      await tester.pump();
      final after = tester.getRect(find.text('Grown\n\n$name'));
      expect(after.height, greaterThan(before.height));
      expect(after.bottom, closeTo(before.bottom, 1));
    });

    testWidgets('an arrival keeps the message under a resting finger', (
      tester,
    ) async {
      final rig = await _openApp(tester, messages: _long);
      await tester.drag(rig._list, const Offset(0, 900));
      await tester.pumpAndSettle();
      final row = find.text(rig.readingPlace().$1);
      final reading = tester.getRect(row);
      // On a message it could still become a long press: no scroll starts yet.
      final finger = await tester.startGesture(reading.center);
      expect(rig.position.isScrollingNotifier.value, isFalse);
      final before = rig.position.pixels;
      rig.setHistory(_long + 3);
      await tester.idle();
      await tester.pump();
      // Not with hit testing, which a list that is dragged turns off.
      expect(rig.position.pixels, greaterThan(before));
      expect(tester.getRect(row).bottom, closeTo(reading.bottom, 1));
      await finger.moveBy(const Offset(0, 30));
      final dragged = rig.position.pixels;
      await finger.moveBy(const Offset(0, 40));
      await tester.pump();
      expect(rig.position.pixels, closeTo(dragged + 40, 1));
      await finger.up();
      await tester.pumpAndSettle();
      expect(rig.marks, [_long], reason: rig.trace);
    });

    testWidgets('an arrival does not stop a running fling', (tester) async {
      final rig = await _openApp(tester, messages: _long);
      await tester.drag(rig._list, const Offset(0, 500));
      await tester.pumpAndSettle();
      await tester.fling(rig._list, const Offset(0, 200), 1200);
      expect(rig.position.isScrollingNotifier.value, isTrue);
      rig.setHistory(_long + 4);
      await tester.idle();
      await tester.pump();
      final position = rig.position.pixels;
      await tester.pump(const Duration(milliseconds: 50));
      expect(rig.position.pixels, greaterThan(position));
      await tester.pumpAndSettle();
    });

    testWidgets(
      'safeguard: an arrival at the bottom stays visible and is read',
      (tester) async {
        final rig = await _openApp(tester, messages: _long);
        rig.setHistory(_long + 1);
        await tester.idle();
        await tester.pump();
        expect(rig.position.pixels, 0);
        rig.expectSeen('Message ${_long + 1}');
        await rig.quiet();
        expect(rig.position.pixels, 0);
        rig.expectSeen('Message ${_long + 1}');
        expect(rig.marks.last, _long + 1);
      },
    );

    testWidgets('jump to newest wins over an arrival', (tester) async {
      final rig = await _openApp(tester, messages: _long);
      await tester.drag(rig._list, const Offset(0, 900));
      await tester.pumpAndSettle();
      rig.setHistory(_long + 1);
      await tester.tap(find.byTooltip('Jump to latest'));
      await tester.pump();
      await tester.pumpAndSettle();
      await rig.quiet();
      expect(rig.position.pixels, 0);
      rig.expectSeen('Message ${_long + 1}');
      expect(rig.marks.last, _long + 1);
    });

    testWidgets(
      'an arrival while older messages load keeps the reading place',
      (tester) async {
        final rig = await _openApp(tester, messages: _long);
        final gate = rig.repository.loadOlderGate = Completer<void>();
        rig.position.jumpTo(rig.position.maxScrollExtent - 100);
        await tester.pump();
        expect(rig.repository.loadOlderCalls, 1);
        final reading = rig.readingPlace();
        rig.setHistory(_long + 1);
        await tester.idle();
        await tester.pump();
        rig.expectReadingPlace(reading);
        gate.complete();
        await tester.pumpAndSettle();
        rig.expectReadingPlace(reading);
        expect(rig.marks, [_long], reason: rig.trace);
      },
    );
  });

  // The way to the info page and back loses nothing (I7).
  group('to the info page and back:', () {
    Finder field() => find.descendant(
      of: find.byType(ConversationScreen, skipOffstage: false),
      matching: find.byType(TextField, skipOffstage: false),
      skipOffstage: false,
    );

    String text(WidgetTester tester) =>
        tester.widget<TextField>(field()).controller!.text;

    testWidgets('CI-90 a text that is too long stays and stays marked', (
      tester,
    ) async {
      final rig = await _openApp(tester, messages: _short);
      final long = 'x' * 9000;
      await tester.enterText(field(), long);
      await tester.pump();
      const marked = 'That message is too long.';
      expect(find.text(marked), findsOneWidget);
      await rig.openInfo();
      await rig.pop();
      expect(text(tester), long);
      expect(find.text(marked), findsOneWidget);
    });

    testWidgets('CI-92 scrolled up: the same message at the same height', (
      tester,
    ) async {
      final rig = await _openApp(tester, messages: _long);
      await tester.drag(rig._list, const Offset(0, 900));
      await tester.pumpAndSettle();
      final reading = rig.readingPlace();
      await rig.openInfo();
      await rig.pop();
      rig.expectReadingPlace(reading);
    });

    for (final (name, scrolled, arriving, refresh) in [
      ('three messages', 900.0, 3, false),
      ('three messages, just above the bottom', 120.0, 3, false),
      ('three messages and a refresh of the router', 900.0, 3, true),
      ('more messages than fit the screen', 900.0, 40, false),
    ]) {
      testWidgets('CI-93 scrolled up, $name arrive under the page: the '
          'reading place stays', (tester) async {
        final rig = await _openApp(tester, messages: _long);
        await tester.drag(rig._list, Offset(0, scrolled));
        await tester.pumpAndSettle();
        final reading = rig.readingPlace();
        await rig.openInfo();
        for (var one = 1; one <= arriving; one += 1) {
          rig.setHistory(_long + one);
          await tester.pump();
        }
        if (refresh) {
          (rig.container.read(sessionControllerProvider.notifier)
                  as _TestSession)
              .change((state) => state.copyWith(credentialsUnsaved: true));
          await tester.pumpAndSettle();
        }
        await rig.quiet();
        await rig.pop();
        await rig.quiet();

        rig.expectReadingPlace(reading);
        expect(rig.marks, [_long], reason: rig.trace);
        rig.position.jumpTo(0);
        await tester.pumpAndSettle();
        await rig.quiet();
        expect(rig.marks.last, _long + arriving, reason: rig.trace);
      });
    }

    // The oldest messages from the day before, when the page opens and after
    // the new ones came. A day line moves when the phone gets another time zone.
    for (final (name, before, after) in [
      ('directly below the message', 20, 20),
      ('that moves away from the message', 20, 23),
      ('above the new messages', _long, _long),
    ]) {
      testWidgets('CI-93 a day line $name: the reading place stays', (
        tester,
      ) async {
        final rig = await _openApp(tester, messages: _long);
        rig.setHistory(_long, dayBefore: before);
        await rig.quiet();
        await tester.drag(rig._list, const Offset(0, 900));
        await tester.pumpAndSettle();
        final reading = rig.readingPlace();
        if (before < _long) {
          expect(reading.$1, 'Message $before');
          expect(find.byType(RelayDateChip).hitTestable(), findsOneWidget);
        }
        await rig.openInfo();
        rig.setHistory(43, dayBefore: after);
        await rig.quiet();
        await rig.pop();
        await rig.quiet();

        rig.expectReadingPlace(reading);
        expect(rig.marks, [_long], reason: rig.trace);
      });
    }

    // Message 41 arrives in the open chat, below the "New messages" line, and
    // is long enough to be read scrolled up. The gap below it gets smaller when
    // 42 joins its group.
    for (final (name, dayBefore) in [
      ('joins its group', 0),
      ('comes on a new day', 41),
    ]) {
      testWidgets('CI-93 the newest message is being read and the next one '
          '$name: the reading place stays', (tester) async {
        final text = List.filled(12, 'A line of a long message.').join('\n');
        List<ChatMessage> history(int count) => [
          for (final one in _history(count, dayBefore: dayBefore))
            one.sequence == 41
                ? message(
                    id: one.id,
                    mine: false,
                    text: text,
                    sequence: 41,
                    at: one.sentAt,
                  )
                : one,
        ];
        final rig = await _openApp(tester, messages: _long);
        final newest = find.text(text);
        double fromBottom() {
          expect(newest.hitTestable(), findsOneWidget, reason: rig.trace);
          return tester.getRect(rig._list).bottom -
              tester.getRect(newest).bottom;
        }

        rig.repository.setMessages('c-1', history(41));
        await rig.quiet();
        await tester.drag(rig._list, const Offset(0, 120));
        await tester.pumpAndSettle();
        expect(rig.position.pixels, greaterThan(48));
        final reading = fromBottom();
        await rig.openInfo();
        rig.repository.setMessages('c-1', history(42));
        await rig.quiet();
        await rig.pop();
        await rig.quiet();

        expect(fromBottom(), closeTo(reading, 1), reason: rig.trace);
        expect(rig.marks, [_long, 41], reason: rig.trace);
      });
    }

    testWidgets('CI-93 without movement the reading place stays too', (
      tester,
    ) async {
      tester.platformDispatcher.accessibilityFeaturesTestValue =
          const FakeAccessibilityFeatures(disableAnimations: true);
      addTearDown(
        tester.platformDispatcher.clearAccessibilityFeaturesTestValue,
      );
      final rig = await _openApp(tester, messages: _long);
      await tester.drag(rig._list, const Offset(0, 900));
      await tester.pumpAndSettle();
      final reading = rig.readingPlace();
      await rig.openInfo();
      rig.setHistory(43);
      await rig.quiet();
      await rig.pop();
      rig.expectReadingPlace(reading);
      expect(rig.marks, [_long], reason: rig.trace);
    });

    // So many messages that finding the place takes several frames.
    for (final (user, onMessage, name) in [
      (null, false, 'it is found'),
      (PointerDeviceKind.touch, false, 'a finger on the list ends it'),
      (PointerDeviceKind.touch, true, 'a finger on a message ends it'),
      (PointerDeviceKind.mouse, false, 'a mouse wheel ends it'),
    ]) {
      testWidgets('CI-93 the place is looked for over several frames: $name', (
        tester,
      ) async {
        final rig = await _openApp(tester, messages: _long);
        await tester.drag(rig._list, const Offset(0, 900));
        await tester.pumpAndSettle();
        final reading = rig.readingPlace();
        await rig.openInfo();
        rig.setHistory(_long + 160);
        final before = rig.position.pixels;
        rig.router.pop();
        for (var frame = 0; frame < 60; frame += 1) {
          await tester.pump(const Duration(milliseconds: 16));
          if (rig.position.pixels != before) break;
        }
        expect(rig.position.pixels, greaterThan(before), reason: rig.trace);
        // The chat slides in from the side: now its messages can be touched.
        for (var frame = 0; frame < 6; frame += 1) {
          await tester.pump(const Duration(milliseconds: 16));
        }
        expect(find.text(reading.$1), findsNothing, reason: 'still looking');

        Future<void> expectStill() async {
          final still = rig.position.pixels;
          for (var frame = 0; frame < 20; frame += 1) {
            await tester.pump(const Duration(milliseconds: 16));
            expect(rig.position.pixels, still, reason: 'frame $frame');
          }
        }

        final center = tester.getCenter(rig._list);
        if (user == PointerDeviceKind.touch) {
          // The finger rests first. On a message it could still become a long
          // press, so no scroll starts yet.
          final finger = await tester.startGesture(
            onMessage
                ? tester.getCenter(find.text(rig.readingPlace().$1))
                : tester.getRect(rig._list).centerRight - const Offset(8, 0),
          );
          await expectStill();
          await finger.moveBy(const Offset(0, 30));
          final dragged = rig.position.pixels;
          await finger.moveBy(const Offset(0, 40));
          expect(rig.position.pixels, closeTo(dragged + 40, 1));
          await finger.up();
          await tester.pumpAndSettle();
          expect(find.text(reading.$1), findsNothing);
        } else if (user == PointerDeviceKind.mouse) {
          final wheel = TestPointer(1, PointerDeviceKind.mouse);
          await tester.sendEventToBinding(wheel.hover(center));
          final before = rig.position.pixels;
          await tester.sendEventToBinding(wheel.scroll(const Offset(0, 30)));
          expect(rig.position.pixels, isNot(before));
          await expectStill();
        } else {
          await tester.pumpAndSettle();
          rig.expectReadingPlace(reading);
        }
        await rig.quiet();

        // Away from the bottom nothing is read; at the bottom all of it is.
        expect(rig.marks, [_long], reason: rig.trace);
        rig.position.jumpTo(0);
        await tester.pumpAndSettle();
        await rig.quiet();
        rig.expectSeen('Message ${_long + 160}');
        expect(rig.marks, [_long, _long + 160], reason: rig.trace);
      });
    }

    testWidgets('CI-93 a change that moves nothing leaves no trace: later the '
        'user scrolls freely', (tester) async {
      List<ChatMessage> read(ChatMessageStatus status) {
        final [newest, second, ...rest] = _history(_long);
        return [
          newest,
          message(
            id: second.id,
            text: second.text,
            sequence: second.sequence,
            at: second.sentAt,
            status: status,
          ),
          ...rest,
        ];
      }

      final rig = await _openApp(
        tester,
        messages: _long,
        beforeOpen: (repository) =>
            repository.messages['c-1'] = read(ChatMessageStatus.sent),
      );
      await tester.drag(rig._list, const Offset(0, 900));
      await tester.pumpAndSettle();
      final reading = rig.readingPlace();
      await rig.openInfo();
      rig.repository.setMessages('c-1', read(ChatMessageStatus.read));
      await rig.quiet();
      await rig.pop();
      rig.expectReadingPlace(reading);

      rig.position.jumpTo(rig.position.maxScrollExtent);
      await tester.pump();
      final further = rig.readingPlace();
      await rig.quiet();
      rig.expectReadingPlace(further);
    });

    testWidgets('CI-05 a send that ends under the page still goes to the '
        'bottom, whatever was being read', (tester) async {
      final rig = await _openApp(tester, messages: _long);
      await tester.drag(rig._list, const Offset(0, 900));
      await tester.pumpAndSettle();
      final gate = rig.repository.sendGate = Completer<void>();
      await tester.enterText(field(), 'On my way');
      await tester.pump();
      await tester.tap(find.byTooltip('Send'));
      await tester.pump();
      await rig.openInfo();
      rig.setHistory(41);
      await rig.quiet();
      gate.complete();
      await tester.pumpAndSettle();
      await rig.pop();
      expect(find.text('On my way').hitTestable(), findsOneWidget);
    });

    testWidgets('CI-94 a send that ends under the page is there once', (
      tester,
    ) async {
      final rig = await _openApp(tester, messages: _short);
      final gate = rig.repository.sendGate = Completer<void>();
      await tester.enterText(field(), 'On my way');
      await tester.pump();
      await tester.tap(find.byTooltip('Send'));
      await tester.pump();
      expect(text(tester), 'On my way');
      await rig.openInfo();
      gate.complete();
      await tester.pumpAndSettle();
      await rig.pop();
      expect(text(tester), isEmpty);
      expect(find.text('On my way'), findsOneWidget);
      expect(rig.repository.sentTexts, ['On my way']);
    });

    testWidgets('CI-95 a send that fails under the page is not lost', (
      tester,
    ) async {
      final rig = await _openApp(tester, messages: _short);
      final gate = rig.repository.sendGate = Completer<void>();
      rig.repository.failures['send'] = const RelayFailure(
        RelayErrorCode.storage,
      );
      await tester.enterText(field(), 'On my way');
      await tester.pump();
      await tester.tap(find.byTooltip('Send'));
      await tester.pump();
      await rig.openInfo();
      gate.complete();
      await tester.pumpAndSettle();
      await rig.pop();
      expect(text(tester), 'On my way');
      // Nothing was stored, so there is no bubble that could say it.
      expect(
        find.text("Your local data couldn't be opened. Try again."),
        findsOneWidget,
      );
    });

    testWidgets('CI-96 older messages that load under the page', (
      tester,
    ) async {
      final rig = await _openApp(tester, messages: _long);
      final gate = rig.repository.loadOlderGate = Completer<void>();
      rig.position.jumpTo(rig.position.maxScrollExtent - 100);
      await tester.pump();
      expect(rig.repository.loadOlderCalls, 1);
      await tester.tap(find.bySemanticsLabel('Chat info for @alice'));
      await tester.pump(const Duration(seconds: 1));
      await tester.pump(const Duration(seconds: 1));
      expect(find.byType(ChatInfoScreen), findsOneWidget);
      gate.complete();
      await tester.pumpAndSettle();
      expect(rig.repository.loadOlderCalls, 1);
      await rig.pop();
      expect(find.byType(CircularProgressIndicator), findsNothing);
    });

    testWidgets('CI-97 the "New messages" line stays where it was', (
      tester,
    ) async {
      final rig = await _openApp(
        tester,
        messages: _short,
        beforeOpen: (repository) =>
            repository.conversations = [conversation(lastRead: 2)],
      );
      double line() => tester.getCenter(find.text('New messages')).dy;
      void expectBetween() {
        expect(
          line(),
          greaterThan(tester.getCenter(find.text('Message 2')).dy),
        );
        expect(line(), lessThan(tester.getCenter(find.text('Message 3')).dy));
      }

      expectBetween();
      await rig.openInfo();
      rig.setHistory(5);
      await rig.quiet();
      await rig.pop();
      rig.expectSeen('Message 5');
      expectBetween();
    });

    testWidgets('CI-99 the phone is turned on the page', (tester) async {
      tester.view.devicePixelRatio = 1;
      tester.view.physicalSize = const Size(400, 800);
      addTearDown(tester.view.reset);
      final rig = await _openApp(tester, messages: _short);
      await tester.enterText(field(), 'Half a thought');
      await tester.pump();
      await rig.openInfo();
      tester.view.physicalSize = const Size(800, 400);
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      expect(find.byType(ChatInfoScreen), findsOneWidget);
      await rig.pop();
      expect(text(tester), 'Half a thought');
    });
  });
}
