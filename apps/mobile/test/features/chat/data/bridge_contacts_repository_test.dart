import 'dart:async';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:relay/bridge/generated/api.dart' as bridge;
import 'package:relay/bridge/generated/api/chat.dart' as bridge_chat;
import 'package:relay/bridge/generated/frb_generated.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/chat/data/bridge_chat_repository.dart';
import 'package:relay/features/chat/data/bridge_contacts_repository.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/contacts_repository.dart';
import 'package:relay/features/chat/domain/chat_report.dart';
import 'package:relay/services/secure_storage/database_key_store.dart';

import '../../../support/fake_rust_lib_api.dart';

class _KeyStore implements DatabaseKeyStore {
  @override
  Future<Uint8List> readOrCreate() async => Uint8List(32);

  @override
  Future<void> delete() async {}
}

/// Only what these calls need. The default seams run over it, so the values
/// are checked where the generated code takes them.
class _Engine extends FakeRustLibApi {
  final List<String> calls = [];

  /// What `configure` and the contact calls throw, one for each call.
  final List<Object> configureErrors = [];
  final List<Object> errors = [];

  /// When set, a contact call waits for it before it answers.
  Completer<void>? gate;

  bridge_chat.BlockedPeoplePageV2 page = const bridge_chat.BlockedPeoplePageV2(
    people: [],
  );
  bridge_chat.ChatContactState? contactState;

  Future<void> _answer(String call) async {
    calls.add(call);
    await gate?.future;
    if (errors.isNotEmpty) throw errors.removeAt(0);
  }

  @override
  Future<void> crateApiChatChatConfigure({
    required String dataDir,
    required List<int> dbKey,
  }) async {
    calls.add('configure');
    if (configureErrors.isNotEmpty) throw configureErrors.removeAt(0);
  }

  @override
  Future<void> crateApiChatChatSetBlocked({
    required String userId,
    String? conversationId,
    required bool blocked,
  }) => _answer('blocked=$blocked $userId $conversationId');

  bridge_chat.ChatReportResult report = const bridge_chat.ChatReportResult(
    status: bridge_chat.ChatReportStatus.sent,
    blocked: true,
  );

  @override
  Future<bridge_chat.ChatReportResult> crateApiChatChatReport({
    required String conversationId,
    required bridge_chat.ChatReportReason reason,
  }) async {
    await _answer('report $conversationId ${reason.name}');
    return report;
  }

  @override
  Future<bridge_chat.BlockedPeoplePageV2> crateApiChatChatBlockedPeopleV2({
    String? cursor,
  }) async {
    await _answer('list $cursor');
    return page;
  }

  @override
  Future<bridge_chat.ChatSummary?> crateApiChatChatConversation({
    required String conversationId,
  }) async => bridge_chat.ChatSummary(
    peerDeleted: false,
    id: conversationId,
    peerUserId: 'u-2',
    peerHandle: 'alice',
    lastSequence: BigInt.zero,
    lastActivity: '2026-12-26T10:00:00Z',
    lastMessageKind: 'none',
    lastMessageState: 'none',
    unreadCount: 0,
    lastReadSequence: BigInt.zero,
    peerDeliveredSequence: BigInt.zero,
    peerReadSequence: BigInt.zero,
    contactState: contactState,
  );
}

Matcher _fails(RelayErrorCode code) =>
    throwsA(isA<RelayFailure>().having((error) => error.code, 'code', code));

bridge.BridgeError _error(String code) =>
    bridge.BridgeError(code: code, message: 'details');

void main() {
  late _Engine engine;
  late BridgeChatRepository chats;
  late BridgeContactsRepository contacts;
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
    contacts = BridgeContactsRepository(chats);
  });

  tearDown(RustLib.dispose);

  group('the contact state of a chat', () {
    test('an older server sends none, and none it stays', () async {
      final chat = await chats.conversation('c-1');
      expect(chat!.contactState, isNull);
      expect(chat.peerUserId, 'u-2');
    });

    test('each value lands in its own field', () async {
      for (final (blockedByMe, endedByMe, canBlock, canReport) in [
        (true, false, false, false),
        (false, true, false, false),
        (false, false, true, false),
        (false, false, false, true),
      ]) {
        engine.contactState = bridge_chat.ChatContactState(
          blockedByMe: blockedByMe,
          endedByMe: endedByMe,
          canBlock: canBlock,
          canReport: canReport,
        );
        expect(
          (await chats.conversation('c-1'))!.contactState,
          ContactState(
            blockedByMe: blockedByMe,
            endedByMe: endedByMe,
            canBlock: canBlock,
            canReport: canReport,
          ),
        );
      }
    });
  });

  test(
    'block and unblock pass their values, with and without a chat',
    () async {
      await contacts.setBlocked(
        userId: 'u-2',
        conversationId: 'c-1',
        blocked: true,
      );
      await contacts.setBlocked(userId: 'u-3', blocked: false);
      expect(engine.calls, [
        'configure',
        'blocked=true u-2 c-1',
        'blocked=false u-3 null',
      ]);
    },
  );

  test('a report passes the chat and each reason by its own name', () async {
    for (final reason in ChatReportReason.values) {
      await contacts.reportPerson(conversationId: 'c-1', reason: reason);
    }
    expect(engine.calls, [
      'configure',
      'report c-1 spam',
      'report c-1 harassment',
      'report c-1 underage',
      'report c-1 sexual',
      'report c-1 threat',
      'report c-1 other',
    ]);
  });

  test('only "sent" is a sent report, with the word of the server', () async {
    for (final (status, blocked, result) in [
      (
        bridge_chat.ChatReportStatus.sent,
        true,
        const ChatReportSent(blocked: true),
      ),
      (
        bridge_chat.ChatReportStatus.sent,
        false,
        const ChatReportSent(blocked: false),
      ),
      (
        bridge_chat.ChatReportStatus.unclear,
        false,
        const ChatReportNotConfirmed(ChatReportProblem.unclear),
      ),
      (
        bridge_chat.ChatReportStatus.limitReached,
        false,
        const ChatReportNotConfirmed(ChatReportProblem.tooMany),
      ),
      (
        bridge_chat.ChatReportStatus.notAvailable,
        false,
        const ChatReportNotConfirmed(ChatReportProblem.chatGone),
      ),
      (
        bridge_chat.ChatReportStatus.refused,
        false,
        const ChatReportNotConfirmed(ChatReportProblem.refused),
      ),
    ]) {
      engine.report = bridge_chat.ChatReportResult(
        status: status,
        blocked: blocked,
      );
      expect(
        await contacts.reportPerson(
          conversationId: 'c-1',
          reason: ChatReportReason.other,
        ),
        result,
      );
    }
  });

  test('the list passes its cursor and maps a page', () async {
    engine.page = const bridge_chat.BlockedPeoplePageV2(
      people: [
        bridge_chat.BlockedPersonRowV2(
          userId: 'u-2',
          handle: 'alice',
          nameHidden: false,
        ),
        bridge_chat.BlockedPersonRowV2(
          userId: 'u-3',
          handle: 'bob',
          nameHidden: false,
        ),
      ],
      nextCursor: 'p2',
    );
    final first = await contacts.blockedPeople();
    expect(first.people, const [
      BlockedPerson(userId: 'u-2', handle: 'alice'),
      BlockedPerson(userId: 'u-3', handle: 'bob'),
    ]);
    expect(first.nextCursor, 'p2');

    engine.page = const bridge_chat.BlockedPeoplePageV2(people: []);
    final last = await contacts.blockedPeople(cursor: 'p2');
    expect(last.people, isEmpty);
    expect(last.nextCursor, isNull);
    expect(engine.calls, ['configure', 'list null', 'list p2']);
  });

  /// The calls, for what holds for each.
  final calls = <String, Future<Object?> Function()>{
    'setBlocked': () => contacts.setBlocked(userId: 'u-2', blocked: true),
    'reportPerson': () => contacts.reportPerson(
      conversationId: 'c-1',
      reason: ChatReportReason.threat,
    ),
    'blockedPeople': () => contacts.blockedPeople(),
  };

  for (final MapEntry(key: name, value: call) in calls.entries) {
    group(name, () {
      test('maps every error kind', () async {
        for (final (thrown, code) in [
          for (final code in RelayErrorCode.values)
            if (code != RelayErrorCode.chatNotConfigured)
              (_error(code.wire) as Object, code),
          (_error('storage_corrupt'), RelayErrorCode.storage),
          (_error('from_the_future'), RelayErrorCode.unknown),
          (StateError('no bridge error'), RelayErrorCode.internal),
        ]) {
          engine.errors.add(thrown);
          await expectLater(call(), _fails(code), reason: '$thrown');
        }
        await call();
      });

      test('after an engine restart it configures again and repeats', () async {
        await call();
        engine.calls.clear();
        engine.errors.add(_error('chat_not_configured'));
        await call();
        expect(engine.calls, hasLength(3));
        expect(engine.calls[1], 'configure');
        expect(engine.calls.last, engine.calls.first);
      });

      test('an engine that can not be configured is not asked', () async {
        engine.configureErrors.add(_error('storage_unreadable'));
        await expectLater(call(), _fails(RelayErrorCode.storage));
        expect(engine.calls, ['configure']);
        await call();
        expect(engine.calls, hasLength(3));
      });

      test('nothing is asked for an account that has gone', () async {
        await call();
        engine.calls.clear();
        current = false;
        await expectLater(call(), _fails(RelayErrorCode.notSignedIn));
        expect(engine.calls, isEmpty);
      });

      test('a late answer of an account that has gone is dropped', () async {
        for (final error in [null, _error('network')]) {
          current = true;
          final gate = engine.gate = Completer<void>();
          if (error != null) engine.errors.add(error);
          final result = expectLater(
            call(),
            _fails(RelayErrorCode.notSignedIn),
          );
          await pumpEventQueue();
          current = false;
          gate.complete();
          await result;
        }
      });

      test('the same after the chat repository was ended', () async {
        final gate = engine.gate = Completer<void>();
        final result = expectLater(call(), _fails(RelayErrorCode.notSignedIn));
        await pumpEventQueue();
        chats.endAccount();
        gate.complete();
        await result;
      });
    });
  }
}
