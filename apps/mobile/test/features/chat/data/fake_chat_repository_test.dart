import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/draft_models.dart';

import '../../../support/chat_fakes.dart';

/// The fake follows the engine's rules for unsent text (ADR-061), so that a
/// message box that breaks one of them fails its tests.
void main() {
  late FakeChatRepository fake;
  late OpenedDraft box;

  Future<DraftSaveResult> save(String text) =>
      fake.saveDraft('c-1', ticket: box.ticket, text: text);
  Future<DraftSendResult> send(String id, String text) =>
      fake.sendDraft('c-1', ticket: box.ticket, sendId: id, text: text);
  Matcher sent({required String next, required bool kept}) => isA<DraftSent>()
      .having((sent) => sent.nextSendId, 'nextSendId', next)
      .having((sent) => sent.draftKept, 'draftKept', kept);
  Matcher notSent(String id) =>
      isA<DraftNotSent>().having((result) => result.sendId, 'sendId', id);

  setUp(() async {
    fake = FakeChatRepository()..messages = {};
    box = await fake.openDraft('c-1');
  });

  test('a used id stores no second message', () async {
    await save('one ');
    expect(
      await send('c-1-send-1', 'one '),
      sent(next: 'c-1-send-2', kept: false),
    );
    await save('two');
    // The same message again: the text saved since stays.
    expect(
      await send('c-1-send-1', 'one'),
      sent(next: 'c-1-send-2', kept: true),
    );
    // The id of another message.
    expect(await send('c-1-send-1', 'two'), notSent('c-1-send-2'));
    expect(fake.sentTexts, ['one']);
    expect(fake.messages['c-1'], hasLength(1));
    expect(fake.drafts['c-1'], 'two');
  });

  test('after an unknown send nothing is saved until its repeat', () async {
    await save('one');
    fake.sendAnswers.add(const DraftSendUnknown());
    await send('c-1-send-1', 'one');
    expect(await save('one more'), DraftSaveResult.sendUnanswered);
    expect(await send('c-1-send-1', ' '), isA<DraftNotAccepted>());
    expect(await save(''), DraftSaveResult.sendUnanswered);
    expect(fake.drafts['c-1'], 'one');

    expect(
      await send('c-1-send-1', 'one'),
      sent(next: 'c-1-send-2', kept: false),
    );
    expect(await save('more'), DraftSaveResult.saved);
  });

  test('a new owner knows nothing of an unknown send', () async {
    fake.sendAnswers.add(const DraftSendUnknown());
    await send('c-1-send-1', 'one');
    box = await fake.openDraft('c-1');
    expect(await save('two'), DraftSaveResult.saved);
  });

  test(
    'only a stored text whose id is unused keeps it for a new owner',
    () async {
      // Nothing is stored.
      box = await fake.openDraft('c-1');
      expect(box.sendId, 'c-1-send-2');
      await save('one');
      box = await fake.openDraft('c-1');
      expect((box.sendId, box.text), ('c-1-send-2', 'one'));
      // The send was stored although its answer was lost.
      fake.setMessages('c-1', [message(clientId: 'c-1-send-2', text: 'one')]);
      box = await fake.openDraft('c-1');
      expect((box.sendId, box.text), ('c-1-send-3', 'one'));
      expect(
        await send('c-1-send-2', 'one'),
        sent(next: 'c-1-send-3', kept: true),
      );
      expect(fake.sentTexts, isEmpty);
    },
  );

  test('the next send uses the id that a prepared answer named', () async {
    fake.sendAnswers.add(const DraftNotSent(sendId: 's-9'));
    expect(await send('c-1-send-1', 'one'), notSent('s-9'));
    await save('one');
    expect(await send('s-9', 'one'), sent(next: 'c-1-send-2', kept: false));
  });

  group('a prepared refusal holds for the commands after it', () {
    test('not open: until a new owner opens', () async {
      fake.saveAnswers.add(DraftSaveResult.notOpen);
      expect(await save('one'), DraftSaveResult.notOpen);
      expect(await save('one'), DraftSaveResult.notOpen);
      expect(await send('c-1-send-1', 'one'), isA<DraftSendNotOpen>());
      box = await fake.openDraft('c-1');
      expect(await save('one'), DraftSaveResult.saved);

      fake.sendAnswers.add(const DraftSendNotOpen());
      expect(await send(box.sendId, 'one'), isA<DraftSendNotOpen>());
      expect(await save('two'), DraftSaveResult.notOpen);
      expect(fake.drafts['c-1'], 'one');
      expect(fake.sentTexts, isEmpty);
    });

    test('replaced: for that owner', () async {
      fake.saveAnswers.add(DraftSaveResult.replaced);
      expect(await save('one'), DraftSaveResult.replaced);
      expect(await save('one'), DraftSaveResult.replaced);
      expect(await send('c-1-send-1', 'one'), isA<DraftSendReplaced>());
      box = await fake.openDraft('c-1');
      fake.sendAnswers.add(const DraftSendReplaced());
      expect(await send(box.sendId, 'one'), isA<DraftSendReplaced>());
      expect(await save('one'), DraftSaveResult.replaced);
      expect(fake.drafts, isEmpty);
    });

    test('ended: for every owner of the session', () async {
      final other = await fake.openDraft('c-2');
      await save('one');
      fake.saveAnswers.add(DraftSaveResult.sessionEnded);
      expect(await save('one'), DraftSaveResult.sessionEnded);
      expect(await send('c-1-send-1', 'one'), isA<DraftSendSessionEnded>());
      expect(
        await fake.saveDraft('c-2', ticket: other.ticket, text: 'two'),
        DraftSaveResult.sessionEnded,
      );
      box = await fake.openDraft('c-1');
      expect(box.text, isEmpty);
      fake.sendAnswers.add(const DraftSendSessionEnded());
      expect(await send(box.sendId, 'one'), isA<DraftSendSessionEnded>());
      expect(await save('one'), DraftSaveResult.sessionEnded);
    });

    test('a send without an answer: until its repeat', () async {
      fake.saveAnswers.add(DraftSaveResult.sendUnanswered);
      expect(await save('one'), DraftSaveResult.sendUnanswered);
      expect(await save('one'), DraftSaveResult.sendUnanswered);
      await send('c-1-send-1', 'one');
      expect(await save('two'), DraftSaveResult.saved);
    });
  });

  test('a prepared "sent" uses up the id and the draft', () async {
    await save('one');
    fake.sendAnswers.add(const DraftSent(nextSendId: 's-9', draftKept: false));
    await send('c-1-send-1', 'one');
    expect(fake.drafts, isEmpty);
    expect(
      await send('c-1-send-1', ' one'),
      sent(next: 's-9', kept: false),
      reason: 'the same message',
    );
    expect(await send('c-1-send-1', 'two'), notSent('s-9'));
    expect(fake.sentTexts, isEmpty);
  });

  test('the limits count bytes', () async {
    expect(await save('é' * 32768), DraftSaveResult.saved);
    expect(await save('${'é' * 32768}a'), DraftSaveResult.tooLong);
    expect(fake.drafts['c-1'], 'é' * 32768);
    expect(await send('c-1-send-1', '${'é' * 4096}a'), isA<DraftNotAccepted>());
    // Only the text without the blanks around it counts.
    expect(await send('c-1-send-1', ' ${'é' * 4096} '), isA<DraftSent>());
    expect(await save(' ' * 65537), DraftSaveResult.saved);
  });

  group('the chat list', () {
    late List<List<ConversationSummary>> lists;

    /// How often the list was read again since the last look.
    Future<int> news() async {
      await pumpEventQueue();
      final count = lists.length;
      lists.clear();
      return count;
    }

    Future<ConversationSummary> row() async {
      final row = (await fake.watchConversations().first).single;
      final single = await fake.conversation('c-1');
      expect(single?.draftPreview, row.draftPreview);
      return row;
    }

    Future<DraftSaveResult> leave(String text) =>
        fake.saveDraft('c-1', ticket: box.ticket, text: text, leaving: true);

    setUp(() async {
      lists = [];
      final reading = fake.watchConversations().listen(lists.add);
      addTearDown(reading.cancel);
      expect(await news(), 1);
    });

    test('shows a draft, but "not sent" and unread messages first', () async {
      expect((await row()).draftPreview, isNull);
      await save('one\n  two');
      expect((await row()).draftPreview, 'one two');
      expect((await row()).lastMessagePreview, 'See you at 12');
      await save('👍' * 81);
      expect((await row()).draftPreview, '${'👍' * 80}…');
      fake.conversations = [conversation(unread: 1)];
      expect((await row()).draftPreview, isNull);
      fake.conversations = [conversation(state: PreviewState.failed)];
      expect((await row()).draftPreview, isNull);
      fake.conversations = [conversation(state: PreviewState.pending)];
      expect((await row()).draftPreview, isNotNull);
      fake.endSession();
      expect((await row()).draftPreview, isNull);
    });

    test('hears of a draft when the chat is left, not of a refusal', () async {
      await save('one');
      expect(await news(), 0);
      await leave('one');
      expect(await news(), 1);
      await leave('');
      expect(await news(), 1);
      for (final (answer, count) in [
        (DraftSaveResult.tooLong, 1),
        (DraftSaveResult.sendUnanswered, 1),
        (DraftSaveResult.notOpen, 0),
        (DraftSaveResult.replaced, 0),
        (DraftSaveResult.sessionEnded, 0),
      ]) {
        fake.saveAnswers.add(answer);
        expect(await leave('one'), answer);
        expect(await news(), count, reason: '$answer');
      }
      fake.failures['saveDraft'] = const RelayFailure(RelayErrorCode.storage);
      await expectLater(leave('one'), throwsA(isA<RelayFailure>()));
      expect(await news(), 1);
    });

    test('hears of a send once, when it is stored', () async {
      await save('one');
      final gate = fake.sendGate = Completer<void>();
      final sending = send('c-1-send-1', 'one');
      expect(await news(), 0);
      expect((await row()).draftPreview, 'one');
      gate.complete();
      await sending;
      expect(await news(), 1);
      expect((await row()).draftPreview, isNull);
      expect((await row()).lastMessagePreview, 'one');
      expect((await row()).previewKind, PreviewKind.self);

      await save('two');
      fake.sendAnswers.add(const DraftSendUnknown());
      await send('c-1-send-2', 'two');
      expect(await news(), 0);
      expect((await row()).draftPreview, 'two');
    });

    test('hears when a message that was not sent is deleted or sent', () async {
      await save('one');
      for (final act in [fake.discard, fake.retry]) {
        fake
          ..conversations = [
            conversation(kind: PreviewKind.self, state: PreviewState.failed),
          ]
          ..messages = {
            'c-1': [message(status: ChatMessageStatus.failed)],
          };
        await act('c-1', 'm-1-client');
        expect(await news(), 1);
        expect((await row()).previewState, isNot(PreviewState.failed));
        expect((await row()).draftPreview, 'one');
      }
    });

    test('hears of reading only when the position moves', () async {
      await save('one');
      fake
        ..conversations = [conversation(unread: 2, lastSequence: 3)]
        ..messages = {
          'c-1': [
            message(id: 'm-3', mine: false, sequence: 3),
            message(id: 'm-2', sequence: 2),
            message(mine: false, sequence: 1),
          ],
        };
      await fake.markRead('c-1', 1);
      expect(await news(), 1);
      expect((await row()).unreadCount, 1);
      expect((await row()).draftPreview, isNull);
      await fake.markRead('c-1', 9);
      expect(await news(), 1);
      expect((await row()).lastReadSequence, 3);
      expect((await row()).unreadCount, 0);
      expect((await row()).draftPreview, 'one');
      await fake.markRead('c-1', 3);
      expect(await news(), 0);
    });
  });
}
