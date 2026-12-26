import 'dart:async';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:relay/bridge/generated/api.dart' as bridge;
import 'package:relay/bridge/generated/api/chat.dart' as bridge_chat;
import 'package:relay/bridge/generated/api/taste.dart' as bridge_taste;
import 'package:relay/bridge/generated/frb_generated.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/chat/data/bridge_chat_repository.dart';
import 'package:relay/features/taste/data/bridge_taste_repository.dart';
import 'package:relay/features/taste/domain/taste_models.dart';
import 'package:relay/services/secure_storage/database_key_store.dart';

import '../../../support/fake_rust_lib_api.dart';
import '../../../support/taste_fakes.dart';

class _KeyStore implements DatabaseKeyStore {
  @override
  Future<Uint8List> readOrCreate() async => Uint8List(32);

  @override
  Future<void> delete() async {}
}

const _card = bridge_taste.TasteCardRow(
  id: 'card-1',
  position: 1,
  description: 'Meme 1',
  picture: 'hash-1',
);

bridge_taste.TasteMembershipRow _membership({
  String intent = 'casual_talk',
  List<String> tags = const ['dry', 'niche'],
}) => bridge_taste.TasteMembershipRow(
  id: 'm-1',
  profile: bridge_taste.TasteProfileRow(
    nickname: 'Kiwi',
    city: 'Pune',
    language: 'en',
    intent: intent,
    humourTags: tags,
  ),
  introductions: true,
  paused: false,
  generation: 4,
);

/// Only what these calls need. The default seam runs over it, so the values are
/// checked where the generated code takes them.
class _Engine extends FakeRustLibApi {
  final List<String> calls = [];
  final List<Object> errors = [];
  Completer<void>? gate;

  bridge_taste.TasteAccessRow row = const bridge_taste.TasteAccessRow(
    available: false,
    refused: false,
    answered: 0,
  );
  bridge_taste.TasteMembershipRow membership = _membership();
  List<bridge_taste.TasteAnswerRow> rows = const [];
  bridge_taste.TasteIntroductionAnswer intro =
      const bridge_taste.TasteIntroductionAnswer();
  String? chat;
  bridge_taste.TasteProfileRow? sent;
  StreamController<bool> unsent = StreamController<bool>.broadcast();

  /// The Memes stream fails at once, every time.
  bool memesBroken = false;

  /// The next chat call says that a restart dropped the configuration.
  bool restarted = false;

  final changes = StreamController<bridge_chat.ChatChangeEvent>.broadcast();

  @override
  Stream<bridge_chat.ChatChangeEvent> crateApiChatChatChangesStream() =>
      changes.stream;

  @override
  Future<List<bridge_chat.ChatSummary>> crateApiChatChatConversations() async =>
      const [];

  @override
  Future<void> crateApiChatChatRefreshConversations() async {}

  @override
  Future<bridge_chat.ChatOpenOutcome> crateApiChatChatOpenOutcome() async {
    calls.add('probe');
    if (restarted) {
      restarted = false;
      throw _error('chat_not_configured');
    }
    return bridge_chat.ChatOpenOutcome(
      recovered: false,
      pendingRestored: BigInt.zero,
      pendingLost: BigInt.zero,
    );
  }

  Future<T> _answer<T>(String call, T Function() answer) async {
    calls.add(call);
    await gate?.future;
    if (errors.isNotEmpty) throw errors.removeAt(0);
    return answer();
  }

  @override
  Future<void> crateApiChatChatConfigure({
    required String dataDir,
    required List<int> dbKey,
  }) async => calls.add('configure');

  @override
  Future<bridge_taste.TasteAccessRow> crateApiTasteTasteAccess() =>
      _answer('access', () => row);

  @override
  Future<bridge_taste.TasteAccessRow> crateApiTasteTasteJoin({
    String? after,
    required bool adult,
    required String consentVersion,
    required bool introductions,
    bridge_taste.TasteProfileRow? entered,
  }) {
    sent = entered;
    return _answer(
      'join $after $adult $consentVersion $introductions',
      () => row,
    );
  }

  @override
  Future<bridge_taste.TasteMembershipRow> crateApiTasteTasteUpdateProfile({
    required String membershipId,
    required int generation,
    required bridge_taste.TasteProfileRow entered,
  }) {
    sent = entered;
    return _answer('profile $membershipId $generation', () => membership);
  }

  @override
  Future<bridge_taste.TasteMembershipRow> crateApiTasteTasteSetPaused({
    required String membershipId,
    required int generation,
    required bool paused,
  }) => _answer('paused $membershipId $generation $paused', () => membership);

  @override
  Future<bridge_taste.TasteMembershipRow> crateApiTasteTasteSetIntroductions({
    required String membershipId,
    required int generation,
    required bool introductions,
  }) => _answer(
    'introductions $membershipId $generation $introductions',
    () => membership,
  );

  @override
  Future<void> crateApiTasteTasteLeave({required String membershipId}) =>
      _answer('leave $membershipId', () {});

  @override
  Future<List<bridge_taste.TasteCardRow>> crateApiTasteTasteDeck({
    required String membershipId,
  }) => _answer('deck $membershipId', () => [_card]);

  @override
  Future<Uint8List> crateApiTasteTastePicture({required String hash}) =>
      _answer('picture $hash', () => tastePixel);

  @override
  Future<List<bridge_taste.TasteAnswerRow>> crateApiTasteTasteAnswers({
    required String membershipId,
  }) => _answer('answers $membershipId', () => rows);

  @override
  Future<void> crateApiTasteTasteAnswer({
    required String membershipId,
    required bridge_taste.TasteAnswerRow entered,
  }) => _answer(
    'answer $membershipId ${entered.cardId} ${entered.answer} ${entered.tone}',
    () {},
  );

  @override
  Stream<bool> crateApiTasteTasteUnsentStream() {
    calls.add('unsent');
    return memesBroken ? Stream.error(_error('storage')) : unsent.stream;
  }

  @override
  Future<void> crateApiTasteTasteFlush() => _answer('flush', () {});

  @override
  Future<bridge_taste.TasteIntroductionAnswer>
  crateApiTasteTasteIntroduction() => _answer('introduction', () => intro);

  @override
  Future<String?> crateApiTasteTasteReply({
    required String introductionId,
    required String reply,
  }) => _answer('reply $introductionId $reply', () => chat);

  @override
  Future<void> crateApiTasteTasteReport({
    required String introductionId,
    required String reason,
  }) => _answer('report $introductionId $reason', () {});
}

Matcher _fails(RelayErrorCode code) =>
    throwsA(isA<RelayFailure>().having((error) => error.code, 'code', code));

bridge.BridgeError _error(String code) =>
    bridge.BridgeError(code: code, message: 'details');

void main() {
  late _Engine engine;
  late BridgeChatRepository chats;
  late BridgeTasteRepository area;
  late bool current;

  setUp(() {
    engine = _Engine();
    RustLib.initMock(api: engine);
    current = true;
    chats = BridgeChatRepository(
      keyStore: _KeyStore(),
      dataDirectory: () async => '/tmp/relay-chat-test',
      userId: 'u-1',
      isCurrentAccount: () => current,
    );
    area = BridgeTasteRepository(chats);
  });

  tearDown(RustLib.dispose);

  test('access maps to each state', () async {
    engine.row = const bridge_taste.TasteAccessRow(
      available: false,
      leaveId: 'm-1',
      introductionId: 'i-1',
      refused: false,
      answered: 0,
    );
    final closed = await area.access() as TasteUnavailable;
    expect(
      (closed.leaveId, closed.introductionId, closed.retry),
      ('m-1', 'i-1', false),
    );
    engine.row = bridge_taste.TasteAccessRow(
      available: true,
      membership: _membership(),
      introductionId: 'i-2',
      refused: false,
      answered: 7,
    );
    final member = await area.access() as TasteMember;
    expect(member.answered, 7);
    expect(member.introductionId, 'i-2');
    expect(member.membership.generation, 4);
    expect(member.membership.introductions, isTrue);
    expect(member.membership.profile.intent, TasteIntent.casualTalk);
    expect(member.membership.profile.humourTags, [
      HumourTag.dry,
      HumourTag.niche,
    ]);
    engine.row = const bridge_taste.TasteAccessRow(
      available: true,
      refused: true,
      answered: 0,
    );
    expect(await area.access(), isA<TasteRefused>());
    engine.row = const bridge_taste.TasteAccessRow(
      available: true,
      refused: false,
      newest: 'm-0',
      answered: 0,
    );
    expect((await area.access() as TasteNewcomer).newest, 'm-0');
  });

  test('join and the changes pass their values', () async {
    await area.join(
      after: 'm-0',
      adult: true,
      introductions: true,
      profile: tasteProfile,
    );
    expect(engine.sent!.intent, 'open');
    expect(engine.sent!.humourTags, ['dry']);
    await area.join(
      after: null,
      adult: false,
      introductions: false,
      profile: tasteProfile,
    );
    expect(engine.sent, isNull, reason: 'a refusal carries no profile');
    final membership = tasteMembership(generation: 4);
    await area.updateProfile(membership, tasteProfile);
    await area.setPaused(membership, true);
    await area.setIntroductions(membership, false);
    await area.leave('m-1');
    expect(engine.calls, [
      'configure',
      'join m-0 true 1 true',
      'join null false 1 false',
      'profile m-1 4',
      'paused m-1 4 true',
      'introductions m-1 4 false',
      'leave m-1',
    ]);
  });

  test('deck, pictures and answers', () async {
    final card = (await area.deck('m-1')).single;
    expect(
      (card.id, card.position, card.description, card.picture),
      ('card-1', 1, 'Meme 1', 'hash-1'),
    );
    expect(await area.picture('hash-1'), tastePixel);
    engine.rows = const [
      bridge_taste.TasteAnswerRow(cardId: 'a', answer: 'like', tone: 'so_me'),
      bridge_taste.TasteAnswerRow(cardId: 'b', answer: 'like', tone: 'later'),
      bridge_taste.TasteAnswerRow(cardId: 'c', answer: 'unknown'),
    ];
    final answers = await area.answers('m-1');
    expect(
      [for (final answer in answers) (answer.answer, answer.tone)],
      [
        (TasteAnswer.like, TasteTone.soMe),
        (TasteAnswer.like, null),
        (TasteAnswer.none, null),
      ],
    );
    engine.calls.clear();
    for (final tone in [null, ...TasteTone.values]) {
      await area.answer(
        'm-1',
        TasteCardAnswer(cardId: 'a', answer: TasteAnswer.like, tone: tone),
      );
    }
    await area.flush();
    expect(engine.calls, [
      'answer m-1 a like null',
      'answer m-1 a like so_me',
      'answer m-1 a like dark_but_funny',
      'answer m-1 a like sending_to_friend',
      'flush',
    ]);
  });

  test('unknown choices of a newer server are neutral', () async {
    engine.membership = _membership(intent: 'unknown', tags: ['unknown']);
    final membership = await area.setPaused(tasteMembership(), true);
    expect(membership.profile.intent, TasteIntent.open);
    expect(membership.profile.humourTags, isEmpty);
  });

  test('introductions, replies and reports', () async {
    for (final (wire, reason) in [
      ('switched_off', NoIntroduction.switchedOff),
      ('not_enough_answers', NoIntroduction.notEnoughAnswers),
      ('waiting', NoIntroduction.waiting),
      ('unknown', NoIntroduction.unknown),
    ]) {
      engine.intro = bridge_taste.TasteIntroductionAnswer(reason: wire);
      expect(await area.introduction(), (introduction: null, reason: reason));
    }
    bridge_taste.TasteIntroductionAnswer open(String reply, String closesAt) =>
        bridge_taste.TasteIntroductionAnswer(
          introduction: bridge_taste.TasteIntroductionRow(
            id: 'i-1',
            nickname: 'Mango',
            shared: const [_card],
            closesAt: closesAt,
            reply: reply,
            conversationId: 'c-1',
          ),
        );
    engine.intro = open('not_now', '2027-01-04T18:00:00Z');
    final found = (await area.introduction()).introduction!;
    expect(
      (found.id, found.nickname, found.reply, found.conversationId),
      ('i-1', 'Mango', IntroductionReply.notNow, 'c-1'),
    );
    expect(found.shared.single.id, 'card-1');
    expect(found.closesAt.toUtc(), DateTime.utc(2027, 1, 4, 18));
    engine.intro = open('unknown', '2027-01-04T18:00:00Z');
    expect((await area.introduction()).introduction!.reply, isNull);
    engine.intro = open('interested', 'soon');
    await expectLater(area.introduction(), _fails(RelayErrorCode.internal));

    engine.calls.clear();
    expect(await area.reply('i-1', IntroductionReply.interested), isNull);
    engine.chat = 'c-2';
    expect(await area.reply('i-1', IntroductionReply.notNow), 'c-2');
    for (final reason in TasteReportReason.values) {
      await area.report('i-1', reason);
    }
    expect(engine.calls, [
      'reply i-1 interested',
      'reply i-1 not_now',
      'report i-1 spam',
      'report i-1 harassment',
      'report i-1 underage',
      'report i-1 sexual',
      'report i-1 threat',
      'report i-1 other',
    ]);
  });

  test('unsent answers are followed until the account ends', () async {
    final events = <Object>[];
    var done = false;
    area.watchUnsent().listen(
      events.add,
      onError: (Object error) => events.add((error as RelayFailure).code),
      onDone: () => done = true,
    );
    await pumpEventQueue();
    engine.unsent
      ..add(true)
      ..addError(_error('storage_corrupt'));
    await pumpEventQueue();
    expect(events, [true, RelayErrorCode.storage]);
    chats.endAccount();
    await pumpEventQueue();
    expect(done, isTrue);
    expect(engine.unsent.hasListener, isFalse);
  });

  test('after an engine restart it follows again', () async {
    chats = BridgeChatRepository(
      keyStore: _KeyStore(),
      dataDirectory: () async => '/tmp/relay-chat-test',
      retryDelay: (_) async {},
      userId: 'u-1',
      isCurrentAccount: () => current,
    );
    final events = <bool>[];
    final subscription = BridgeTasteRepository(chats)
        .watchUnsent()
        .listen(events.add);
    addTearDown(subscription.cancel);
    await pumpEventQueue();
    // The engine that stops closes its streams.
    engine.restarted = true;
    final stopped = engine.unsent;
    engine.unsent = StreamController<bool>.broadcast();
    await stopped.close();
    await pumpEventQueue();
    engine.unsent.add(true);
    await pumpEventQueue();
    expect(events, [true]);
    expect(engine.calls, [
      'configure',
      'unsent',
      'probe',
      'configure',
      'probe',
      'unsent',
    ]);
    chats.endAccount();
  });

  test('a Memes part that stays broken never disturbs the chats', () async {
    var retries = 0;
    chats = BridgeChatRepository(
      keyStore: _KeyStore(),
      dataDirectory: () async => '/tmp/relay-chat-test',
      retryDelay: (_) =>
          ++retries < 10 ? Future<void>.value() : Completer<void>().future,
      userId: 'u-1',
      isCurrentAccount: () => current,
    );
    var lists = 0;
    final conversations = chats.watchConversations().listen((_) => lists += 1);
    addTearDown(conversations.cancel);
    await pumpEventQueue();
    engine.memesBroken = true;
    final memes = BridgeTasteRepository(chats)
        .watchUnsent()
        .listen((_) {}, onError: (Object _) {});
    await pumpEventQueue(times: 200);
    expect(engine.calls.where((call) => call == 'unsent'), hasLength(10));
    expect(engine.calls.where((call) => call == 'configure'), hasLength(1));
    final before = lists;
    engine.changes.add(
      const bridge_chat.ChatChangeEvent(kind: 'conversations'),
    );
    await pumpEventQueue();
    expect(lists, greaterThan(before));
    unawaited(memes.cancel());
    chats.endAccount();
  });

  /// Every call, for what holds for each.
  Map<String, Future<Object?> Function()> every() => {
    'access': area.access,
    'join': () => area.join(
      after: null,
      adult: false,
      introductions: false,
      profile: null,
    ),
    'updateProfile': () => area.updateProfile(tasteMembership(), tasteProfile),
    'setPaused': () => area.setPaused(tasteMembership(), true),
    'setIntroductions': () => area.setIntroductions(tasteMembership(), true),
    'leave': () => area.leave('m-1'),
    'deck': () => area.deck('m-1'),
    'picture': () => area.picture('hash-1'),
    'answers': () => area.answers('m-1'),
    'answer': () => area.answer(
      'm-1',
      const TasteCardAnswer(cardId: 'a', answer: TasteAnswer.pass),
    ),
    'flush': area.flush,
    'introduction': area.introduction,
    'reply': () => area.reply('i-1', IntroductionReply.interested),
    'report': () => area.report('i-1', TasteReportReason.spam),
  };

  test('every call maps every error', () async {
    for (final MapEntry(key: name, value: call) in every().entries) {
      for (final (thrown, code) in [
        for (final code in RelayErrorCode.values)
          if (code != RelayErrorCode.chatNotConfigured)
            (_error(code.wire) as Object, code),
        (_error('storage_corrupt'), RelayErrorCode.storage),
        (_error('matching_unavailable'), RelayErrorCode.unknown),
        (StateError('no bridge error'), RelayErrorCode.internal),
      ]) {
        engine.errors.add(thrown);
        await expectLater(call(), _fails(code), reason: '$name $thrown');
      }
    }
  });

  test('every call configures again after an engine restart', () async {
    for (final MapEntry(key: name, value: call) in every().entries) {
      await area.flush();
      engine.calls.clear();
      engine.errors.add(_error('chat_not_configured'));
      await call();
      expect(engine.calls, hasLength(3), reason: name);
      expect(engine.calls[1], 'configure', reason: name);
    }
  });

  test('nothing is asked or returned for an account that has gone', () async {
    for (final MapEntry(key: name, value: call) in every().entries) {
      current = true;
      final gate = engine.gate = Completer<void>();
      final late = expectLater(
        call(),
        _fails(RelayErrorCode.notSignedIn),
        reason: name,
      );
      await pumpEventQueue();
      current = false;
      gate.complete();
      await late;
      engine.calls.clear();
      await expectLater(call(), _fails(RelayErrorCode.notSignedIn));
      expect(engine.calls, isEmpty, reason: name);
    }
  });
}
