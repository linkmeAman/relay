import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:relay/bridge/generated/api.dart' as bridge;
import 'package:relay/bridge/generated/api/draft.dart' as bridge_draft;
import 'package:relay/bridge/generated/frb_generated.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/chat/data/bridge_chat_repository.dart';
import 'package:relay/features/chat/data/draft_models.dart';
import 'package:relay/services/secure_storage/database_key_store.dart';

import '../../../support/fake_rust_lib_api.dart';

class _KeyStore implements DatabaseKeyStore {
  Object? error;

  @override
  Future<Uint8List> readOrCreate() async {
    if (error case final error?) throw error;
    return Uint8List(32);
  }

  @override
  Future<void> delete() async {}
}

bridge.BridgeError _error(String code) =>
    bridge.BridgeError(code: code, message: '');

bridge_draft.DraftSendResult _answer(
  bridge_draft.DraftSendKind kind, {
  String? sendId,
  bool draftKept = false,
}) => bridge_draft.DraftSendResult(
  kind: kind,
  sendId: sendId,
  draftKept: draftKept,
);

Matcher _throws(RelayErrorCode code) => throwsA(
  isA<RelayFailure>().having((failure) => failure.code, 'code', code),
);

/// Unsent text through the repository and the real bridge adapter (ADR-061).
void main() {
  late FakeRustLibApi api;
  late _KeyStore keyStore;
  late BridgeChatRepository repository;
  late bool current;

  /// The calls that reached the engine, in order.
  late List<String> calls;

  /// What the engine does with the next save and send.
  late List<Object> answers;

  Object next() {
    final answer = answers.removeAt(0);
    if (answer is bridge.BridgeError) throw answer;
    return answer;
  }

  setUp(() {
    api = FakeRustLibApi();
    RustLib.initMock(api: api);
    keyStore = _KeyStore();
    current = true;
    calls = [];
    answers = [];
    api
      ..onChatConfigure = ({required dataDir, required dbKey}) async {
        calls.add('configure');
      }
      ..onDraftOpen = ({required conversationId}) async {
        calls.add('open $conversationId');
        return next() as bridge_draft.OpenedDraft;
      }
      ..onDraftSave =
          ({
            required conversationId,
            required ticket,
            required text,
            required leaving,
          }) async {
            calls.add('save $conversationId $ticket "$text" $leaving');
            return next() as bridge_draft.DraftSaveResult;
          }
      ..onDraftSend =
          ({
            required conversationId,
            required ticket,
            required sendId,
            required text,
          }) async {
            calls.add('send $conversationId $ticket $sendId "$text"');
            return next() as bridge_draft.DraftSendResult;
          };
    repository = BridgeChatRepository(
      keyStore: keyStore,
      dataDirectory: () async => '/tmp/relay-draft-test',
      isCurrentAccount: () => current,
    );
  });

  tearDown(RustLib.dispose);

  final ticket = BigInt.from(7);
  Future<DraftSaveResult> save({bool leaving = false}) => repository.saveDraft(
    'c-1',
    ticket: ticket,
    text: ' one ',
    leaving: leaving,
  );
  Future<DraftSendResult> send() =>
      repository.sendDraft('c-1', ticket: ticket, sendId: 's-1', text: ' one ');
  const sent = 'send c-1 7 s-1 " one "';

  test('hands everything over as it is, the text as typed', () async {
    answers = [
      bridge_draft.OpenedDraft(ticket: ticket, text: ' one ', sendId: 's-1'),
      bridge_draft.DraftSaveResult.saved,
      bridge_draft.DraftSaveResult.saved,
      _answer(bridge_draft.DraftSendKind.sent, sendId: 's-2', draftKept: true),
    ];

    final opened = await repository.openDraft('c-1');
    expect(
      (opened.ticket, opened.text, opened.sendId),
      (ticket, ' one ', 's-1'),
    );
    await save();
    await save(leaving: true);
    final result = await send() as DraftSent;
    expect((result.nextSendId, result.draftKept), ('s-2', true));
    expect(calls, [
      'configure',
      'open c-1',
      'save c-1 7 " one " false',
      'save c-1 7 " one " true',
      sent,
    ]);
  });

  test('every answer to a save has a value of its own', () async {
    for (final (answer, result) in [
      (bridge_draft.DraftSaveResult.saved, DraftSaveResult.saved),
      (bridge_draft.DraftSaveResult.tooLong, DraftSaveResult.tooLong),
      (
        bridge_draft.DraftSaveResult.sendUnanswered,
        DraftSaveResult.sendUnanswered,
      ),
      (bridge_draft.DraftSaveResult.notOpen, DraftSaveResult.notOpen),
      (bridge_draft.DraftSaveResult.replaced, DraftSaveResult.replaced),
      (bridge_draft.DraftSaveResult.sessionEnded, DraftSaveResult.sessionEnded),
    ]) {
      answers = [answer];
      expect(await save(), result);
    }
  });

  test('every certain answer to a send has a type of its own', () async {
    answers = [_answer(bridge_draft.DraftSendKind.notSent, sendId: 's-2')];
    expect((await send() as DraftNotSent).sendId, 's-2');
    for (final (kind, type) in [
      (bridge_draft.DraftSendKind.unknown, isA<DraftSendUnknown>()),
      (bridge_draft.DraftSendKind.notReached, isA<DraftSendNotReached>()),
      (bridge_draft.DraftSendKind.notAccepted, isA<DraftNotAccepted>()),
      (bridge_draft.DraftSendKind.notOpen, isA<DraftSendNotOpen>()),
      (bridge_draft.DraftSendKind.replaced, isA<DraftSendReplaced>()),
      (bridge_draft.DraftSendKind.sessionEnded, isA<DraftSendSessionEnded>()),
    ]) {
      answers = [_answer(kind)];
      expect(await send(), type);
    }
  });

  // `invalid_input` is also what the engine says when it stops in the middle.
  for (final code in [
    'invalid_input',
    'internal',
    'not_signed_in',
    'storage',
    'something_new',
  ]) {
    test(
      'a send that ends with $code has no answer, and is not repeated',
      () async {
        answers = [_error(code)];
        expect(await send(), isA<DraftSendNoAnswer>());
        expect(calls, ['configure', sent]);
      },
    );
  }

  test('a send that never left the app did nothing', () async {
    keyStore.error = StateError('locked');
    expect(await send(), isA<DraftSendNotReached>());
    expect(calls, isEmpty);
  });

  test('after an engine restart it configures and asks once more', () async {
    answers = [
      bridge_draft.DraftSaveResult.saved,
      _error('chat_not_configured'),
      bridge_draft.DraftSaveResult.notOpen,
    ];
    await save();
    expect(await save(), DraftSaveResult.notOpen);
    const saved = 'save c-1 7 " one " false';
    expect(calls, ['configure', saved, saved, 'configure', saved]);

    // The repeat of a send keeps its id.
    calls.clear();
    answers = [
      _error('chat_not_configured'),
      _answer(bridge_draft.DraftSendKind.sent, sendId: 's-2'),
    ];
    expect(await send(), isA<DraftSent>());
    expect(calls, [sent, 'configure', sent]);

    calls.clear();
    answers = [_error('chat_not_configured'), _error('chat_not_configured')];
    expect(await send(), isA<DraftSendNoAnswer>());
    expect(calls, [sent, 'configure', sent]);
  });

  test('a failed open and a failed save are thrown, once', () async {
    answers = [_error('not_signed_in'), _error('storage')];
    await expectLater(
      repository.openDraft('c-1'),
      _throws(RelayErrorCode.notSignedIn),
    );
    await expectLater(save(), _throws(RelayErrorCode.storage));
    expect(calls, ['configure', 'open c-1', 'save c-1 7 " one " false']);
  });

  test('nothing reaches the engine for an account that has ended', () async {
    current = false;
    await expectLater(
      repository.openDraft('c-1'),
      _throws(RelayErrorCode.notSignedIn),
    );
    expect(await save(), DraftSaveResult.sessionEnded);
    expect(await send(), isA<DraftSendSessionEnded>());
    expect(calls, isEmpty);
  });

  test(
    'an ended account gets no text from an answer that comes late',
    () async {
      api.onDraftOpen = ({required conversationId}) async {
        repository.endAccount();
        return bridge_draft.OpenedDraft(
          ticket: ticket,
          text: 'one',
          sendId: 's-1',
        );
      };
      await expectLater(
        repository.openDraft('c-1'),
        _throws(RelayErrorCode.notSignedIn),
      );
    },
  );

  test('a failure as the account ends means signed out', () async {
    api
      ..onDraftSave =
          ({
            required conversationId,
            required ticket,
            required text,
            required leaving,
          }) async {
            current = false;
            throw _error('not_signed_in');
          }
      ..onDraftSend =
          ({
            required conversationId,
            required ticket,
            required sendId,
            required text,
          }) async {
            current = false;
            throw _error('invalid_input');
          };
    expect(await save(), DraftSaveResult.sessionEnded);
    current = true;
    expect(await send(), isA<DraftSendSessionEnded>());
  });
}
