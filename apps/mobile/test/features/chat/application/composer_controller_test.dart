import 'dart:async';

import 'package:fake_async/fake_async.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/chat/application/chat_providers.dart';
import 'package:relay/features/chat/data/chat_repository.dart';
import 'package:relay/features/chat/data/draft_models.dart';

import '../../../support/chat_fakes.dart';

/// An engine whose every answer the test gives by hand. It fails the test when
/// a command comes before the last one was answered.
class _Engine extends FakeChatRepository {
  /// Every command: `open`, `save 1 "text"`, `leave 1 "text"` or
  /// `send 1 s-1 "text"`, with the ticket it came with.
  final log = <String>[];
  Completer<Object>? _asked;

  bool get waits => _asked != null;

  Future<T> _ask<T>(String command) async {
    expect(waits, isFalse, reason: 'two commands at once: $command after $log');
    log.add(command);
    return await (_asked = Completer<Object>()).future as T;
  }

  /// Answers the command under way; a [RelayFailure] is thrown.
  void answer(Object value) {
    final asked = _asked!;
    _asked = null;
    value is RelayFailure ? asked.completeError(value) : asked.complete(value);
  }

  @override
  Future<OpenedDraft> openDraft(String conversationId) => _ask('open');

  @override
  Future<DraftSaveResult> saveDraft(
    String conversationId, {
    required BigInt ticket,
    required String text,
    bool leaving = false,
  }) => _ask('${leaving ? 'leave' : 'save'} $ticket "$text"');

  @override
  Future<DraftSendResult> sendDraft(
    String conversationId, {
    required BigInt ticket,
    required String sendId,
    required String text,
  }) => _ask('send $ticket $sendId "$text"');
}

const _failure = RelayFailure(RelayErrorCode.storage);

/// One chat with its message box, in fake time (TST-004).
class _Chat {
  _Chat(this.async) {
    enter();
  }

  final FakeAsync async;
  final engine = _Engine();
  late final providers = ProviderContainer(
    overrides: [chatRepositoryProvider.overrideWithValue(engine)],
  );
  ProviderSubscription<ComposerState>? _screen;
  final states = <ComposerState>[];

  ComposerController get box =>
      providers.read(composerProvider('c-1').notifier);
  ComposerState get state => providers.read(composerProvider('c-1'));
  bool get settled => providers.read(composerSettledProvider('c-1'));
  bool get inMemory => providers.read(composerProvider('c-1').exists);

  /// The commands since the last look.
  List<String> get commands {
    final log = [...engine.log];
    engine.log.clear();
    return log;
  }

  void enter() {
    _screen = providers.listen(
      composerProvider('c-1'),
      (_, next) => states.add(next),
    );
    async.flushMicrotasks();
  }

  void leave() {
    box.leave();
    _screen!.close();
    _screen = null;
    _pump();
  }

  void toBackground() {
    providers.read(openComposersProvider).saveNow();
    async.flushMicrotasks();
  }

  void type(String text) {
    box.edit(text);
    async.flushMicrotasks();
  }

  void wait(Duration time) => async.elapse(time);

  /// Longer than any timer of the box.
  void waitLong() => wait(const Duration(minutes: 1));

  void answer(Object value) {
    engine.answer(value);
    _pump();
  }

  void _pump() {
    async.flushMicrotasks();
    unawaited(providers.pump());
    async
      ..elapse(Duration.zero)
      ..flushMicrotasks();
  }

  void opened([String text = '', int ticket = 1, String id = 's-1']) =>
      answer(OpenedDraft(ticket: BigInt.from(ticket), text: text, sendId: id));

  void saved() => answer(DraftSaveResult.saved);

  SendResult? Function() send(String text) => _result(box.send(text));

  SendResult? Function() tryAgain() => _result(box.tryAgain());

  SendResult? Function() _result(Future<SendResult> sending) {
    SendResult? result;
    unawaited(sending.then((value) => result = value));
    async.flushMicrotasks();
    return () => result;
  }

  /// Types [text], waits for its save and answers it.
  void typeAndSave(String text) {
    type(text);
    wait(DraftSaveTimes.pause);
    saved();
  }
}

void _test(String name, void Function(_Chat chat) body) => test(
  name,
  () => fakeAsync((async) {
    final chat = _Chat(async);
    body(chat);
    chat.providers.dispose();
    expect(async.pendingTimers, isEmpty);
  }),
);

const _sent = DraftSent(nextSendId: 's-2', draftKept: false);

void main() {
  group('reading', () {
    _test('DT-46 the box takes nothing until the stored text is there', (chat) {
      expect(chat.commands, ['open']);
      expect(chat.state.takesText, isFalse);
      expect(chat.state.notice, isNull);
      chat.type('too early');
      chat.toBackground();
      chat.waitLong();
      expect(chat.state.text, isEmpty);
      expect(chat.send('too early')(), isA<SendSkipped>());

      chat.opened(' stored ');
      expect(chat.state.text, ' stored ');
      expect(chat.state.takesText, isTrue);
      chat.toBackground();
      chat.waitLong();
      expect(chat.commands, isEmpty, reason: 'nothing changed');
    });

    _test('DT-47 a failed read keeps it closed and saves nothing', (chat) {
      chat.answer(_failure);
      expect(chat.state.takesText, isFalse);
      expect(chat.state.notice, ComposerNotice.unreadable);
      expect(chat.state.tryingAgain, isFalse);
      chat.type('too early');
      chat.toBackground();
      chat.waitLong();
      expect(chat.commands, ['open']);

      chat.tryAgain();
      chat.tryAgain();
      expect(chat.commands, ['open']);
      expect(chat.state.notice, ComposerNotice.unreadable);
      expect(chat.state.tryingAgain, isTrue);
      chat.opened('stored');
      expect(chat.state.text, 'stored');
      expect(chat.state.notice, isNull);
      expect(chat.state.takesText, isTrue);
    });

    _test('a failed read is tried again by the next visit', (chat) {
      chat.answer(_failure);
      chat.leave();
      expect(chat.inMemory, isFalse);
      chat.enter();
      expect(chat.commands, ['open', 'open']);
      chat.opened('stored');
      expect(chat.state.text, 'stored');
    });

    _test('a visit that ends before the answer does not ask twice', (chat) {
      chat.leave();
      chat.enter();
      chat.opened('stored');
      expect(chat.commands, ['open']);
      expect(chat.state.text, 'stored');
    });
  });

  group('DT-48 saving', () {
    _test('one second after the last key, once', (chat) {
      chat.opened();
      chat.commands;
      chat.type('o');
      chat.wait(const Duration(milliseconds: 900));
      chat.type('one');
      chat.wait(const Duration(milliseconds: 999));
      expect(chat.commands, isEmpty);
      chat.wait(const Duration(milliseconds: 1));
      expect(chat.commands, ['save 1 "one"']);
      chat.saved();
      chat.waitLong();
      chat.toBackground();
      expect(chat.commands, isEmpty);
    });

    _test('every three seconds while typing goes on', (chat) {
      chat.opened();
      chat.commands;
      final times = <int>[];
      for (var half = 0; half < 20; half += 1) {
        chat.type('x' * (half + 1));
        chat.wait(const Duration(milliseconds: 500));
        if (!chat.engine.waits) continue;
        times.add(half + 1);
        expect(chat.commands, ['save 1 "${'x' * (half + 1)}"']);
        chat.saved();
      }
      expect(times, [6, 12, 18]);
    });

    _test('never while one runs, and then only the newest text', (chat) {
      chat.opened();
      chat.commands;
      chat.type('one');
      chat.wait(DraftSaveTimes.pause);
      for (final text in ['one t', 'one tw', 'one two']) {
        chat.type(text);
        chat.wait(const Duration(seconds: 2));
      }
      expect(chat.commands, ['save 1 "one"']);
      chat.saved();
      expect(chat.commands, ['save 1 "one two"']);
      chat.saved();
      chat.waitLong();
      expect(chat.commands, isEmpty);
    });

    _test('not when the text is back to what is stored', (chat) {
      chat.opened('one');
      chat.commands;
      chat.type('one ');
      chat.type('one');
      chat.waitLong();
      expect(chat.commands, isEmpty);
    });

    _test('at once when the box is emptied, also to spaces', (chat) {
      chat.opened('one');
      chat.commands;
      chat.type('  ');
      expect(chat.commands, ['save 1 "  "']);
      chat.saved();
      chat.type('');
      chat.leave();
      expect(chat.commands, ['leave 1 ""'], reason: 'the list has not heard');
      chat.saved();
      expect(chat.inMemory, isFalse);
    });

    _test('changes nothing on the screen', (chat) {
      chat.opened();
      chat.type('one');
      chat.states.clear();
      chat.wait(DraftSaveTimes.pause);
      chat.saved();
      expect(chat.states, isEmpty);
    });

    _test('DT-50 at once when the app goes to the background', (chat) {
      chat.opened();
      chat.commands;
      chat.type('one');
      chat.toBackground();
      expect(chat.commands, ['save 1 "one"']);
      chat.toBackground();
      chat.saved();
      chat.waitLong();
      expect(chat.commands, isEmpty);
    });
  });

  group('leaving', () {
    _test('saves at once and tells the chat list', (chat) {
      chat.opened();
      chat.commands;
      chat.type('one');
      chat.leave();
      expect(chat.commands, ['leave 1 "one"']);
      chat.saved();
      expect(chat.state.text, 'one');
      expect(chat.commands, isEmpty, reason: 'it stayed in memory');
    });

    _test('tells the list of an earlier save, once', (chat) {
      chat.opened();
      chat.typeAndSave('one');
      chat.commands;
      chat.leave();
      expect(chat.commands, ['leave 1 "one"']);
      chat.saved();
      chat.enter();
      chat.leave();
      chat.toBackground();
      expect(chat.commands, isEmpty);
    });

    _test('does nothing when nothing was typed', (chat) {
      chat.opened('one');
      chat.commands;
      chat.leave();
      expect(chat.commands, isEmpty);
    });

    // The box is empty and stored, so only the news for the list keeps it.
    void leaveEmptied(_Chat chat) {
      chat.opened();
      chat.typeAndSave('one');
      chat.type('');
      chat.saved();
      chat.commands;
      chat.leave();
      expect(chat.commands, ['leave 1 ""']);
      expect(chat.inMemory, isTrue);
    }

    _test('an emptied box stays until the list was told', (chat) {
      leaveEmptied(chat);
      chat.enter();
      expect(chat.commands, isEmpty, reason: 'no second owner');
      chat.saved();
      chat.leave();
      expect(chat.commands, isEmpty);
      expect(chat.inMemory, isFalse);
    });

    _test('an emptied box tells the list again after "not open"', (chat) {
      leaveEmptied(chat);
      chat.answer(DraftSaveResult.notOpen);
      expect(chat.commands, ['open']);
      chat.opened('', 2);
      expect(chat.commands, ['leave 2 ""']);
      chat.saved();
      expect(chat.commands, isEmpty);
      expect(chat.inMemory, isFalse);
    });

    _test('comes after a save under way', (chat) {
      chat.opened();
      chat.commands;
      chat.type('one');
      chat.wait(DraftSaveTimes.pause);
      chat.type('one two');
      chat.leave();
      expect(chat.commands, ['save 1 "one"']);
      chat.saved();
      expect(chat.commands, ['leave 1 "one two"']);
      chat.saved();
      expect(chat.commands, isEmpty);
    });
  });

  group('DT-55 a save that fails', () {
    _test('says so, stays in memory and tries again with the next change', (
      chat,
    ) {
      chat.opened();
      chat.commands;
      chat.type('one');
      chat.wait(DraftSaveTimes.pause);
      chat.answer(_failure);
      expect(chat.state.notice, ComposerNotice.notSaved);
      expect(chat.state.takesText, isTrue);
      chat.waitLong();
      expect(chat.commands, ['save 1 "one"'], reason: 'not by itself');

      chat.type('one two');
      chat.wait(DraftSaveTimes.pause);
      expect(chat.state.notice, ComposerNotice.notSaved);
      chat.saved();
      expect(chat.commands, ['save 1 "one two"']);
      expect(chat.state.notice, isNull);
    });

    _test('tries again on leaving and on going to the background', (chat) {
      chat.opened();
      chat.commands;
      chat.type('one');
      chat.toBackground();
      chat.answer(_failure);
      chat.leave();
      chat.answer(_failure);
      chat.toBackground();
      chat.answer(_failure);
      expect(chat.commands, ['save 1 "one"', 'leave 1 "one"', 'leave 1 "one"']);
      expect(chat.state.text, 'one');
      expect(chat.state.notice, ComposerNotice.notSaved);
      chat.toBackground();
      chat.saved();
      expect(chat.state.notice, isNull);
    });

    _test('nobody knows what is stored, so the old text is saved too', (chat) {
      chat.opened('one');
      chat.commands;
      chat.type('one two');
      chat.wait(DraftSaveTimes.pause);
      chat.answer(_failure);
      chat.type('one');
      chat.wait(DraftSaveTimes.pause);
      expect(chat.commands, ['save 1 "one two"', 'save 1 "one"']);
      chat.saved();
      expect(chat.state.notice, isNull);
    });

    _test('an emptied box does not get its text back', (chat) {
      chat.opened('one');
      chat.type('');
      chat.answer(_failure);
      chat.commands;
      chat.leave();
      chat.answer(_failure);
      chat.enter();
      expect(chat.state.text, isEmpty);
      expect(chat.state.notice, ComposerNotice.notSaved);
      expect(chat.commands, ['leave 1 ""']);
      chat.toBackground();
      chat.saved();
      expect(chat.state.notice, isNull);
    });
  });

  group('what is asked for while a save runs is not forgotten', () {
    void saving(_Chat chat, String text) {
      chat.type(text);
      chat.wait(DraftSaveTimes.pause);
      expect(chat.commands, ['save 1 "$text"']);
    }

    for (final (name, ask, asked) in [
      ('Back', (_Chat chat) => chat.leave(), 'leave 1 "one two"'),
      ('background', (_Chat chat) => chat.toBackground(), 'save 1 "one two"'),
      (
        'the timer',
        (_Chat chat) => chat.wait(DraftSaveTimes.pause),
        'save 1 "one two"',
      ),
      ('an emptied box', (_Chat chat) => chat.type(''), 'save 1 ""'),
    ]) {
      _test('it fails: $name still saves, once', (chat) {
        chat.opened();
        chat.commands;
        saving(chat, 'one');
        chat.type('one two');
        ask(chat);
        chat.answer(_failure);
        expect(chat.commands, [asked]);
        chat.answer(_failure);
        chat.waitLong();
        expect(chat.commands, isEmpty, reason: 'no loop');
        expect(chat.state.notice, ComposerNotice.notSaved);
      });
    }

    _test('it fails: the background asks for the same text again', (chat) {
      chat.opened();
      chat.commands;
      saving(chat, 'one');
      chat.toBackground();
      chat.answer(_failure);
      expect(chat.commands, ['save 1 "one"']);
      chat.toBackground();
      chat.saved();
      expect(chat.commands, isEmpty, reason: 'it is stored now');
    });

    _test('opening again fails: Back still saves, once', (chat) {
      chat.opened();
      chat.commands;
      saving(chat, 'one');
      chat.answer(DraftSaveResult.notOpen);
      chat.leave();
      chat.answer(_failure);
      expect(chat.commands, ['open', 'open']);
      chat.answer(_failure);
      chat.waitLong();
      expect(chat.commands, isEmpty, reason: 'no loop');
      expect(chat.state.notice, ComposerNotice.notSaved);
      chat.toBackground();
      chat.opened('', 2);
      expect(chat.commands, ['open', 'leave 2 "one"']);
      chat.saved();
    });

    _test('deleted text does not stay stored', (chat) {
      chat.opened();
      chat.commands;
      saving(chat, 'secret');
      chat.type('');
      chat.saved();
      expect(chat.commands, ['save 1 ""']);
      chat.saved();
      expect(chat.commands, isEmpty);
    });

    for (final (name, ask, asked) in [
      ('Back', (_Chat chat) => chat.leave(), 'leave 1 "A"'),
      ('background', (_Chat chat) => chat.toBackground(), 'save 1 "A"'),
      (
        'the timer',
        (_Chat chat) => chat.wait(DraftSaveTimes.pause),
        'save 1 "A"',
      ),
    ]) {
      for (final early in [true, false]) {
        _test('back to the text before it, then $name '
            '${early ? 'before' : 'after'} the answer', (chat) {
          chat.opened('A');
          chat.commands;
          saving(chat, 'AB');
          chat.type('A');
          if (early) ask(chat);
          chat.saved();
          if (!early) ask(chat);
          expect(chat.commands, [asked]);
          chat.saved();
          chat.waitLong();
          expect(chat.commands, isEmpty);
        });
      }
    }

    _test('there and back again to the text under way needs no save', (chat) {
      chat.opened('A');
      chat.commands;
      saving(chat, 'AB');
      chat.type('ABC');
      chat.toBackground();
      chat.type('AB');
      chat.saved();
      chat.waitLong();
      expect(chat.commands, isEmpty);
    });

    _test('back to the stored text during a send: saved after it', (chat) {
      chat.opened('A');
      chat.type('AB');
      chat.send('AB');
      chat.type('A');
      chat.toBackground();
      chat.commands;
      chat.answer(_sent);
      expect(chat.state.text, 'A');
      expect(chat.commands, ['save 1 "A"']);
      chat.saved();
    });
  });

  _test('a text too long to be kept says so and is not tried again', (chat) {
    chat.opened('one');
    chat.typeAndSave('one two');
    chat.commands;
    chat.type('long');
    chat.wait(DraftSaveTimes.pause);
    chat.answer(DraftSaveResult.tooLong);
    expect(chat.state.notice, ComposerNotice.tooLong);
    chat.toBackground();
    chat.waitLong();
    expect(chat.commands, ['save 1 "long"']);
    chat.leave();
    expect(chat.commands, ['leave 1 "long"'], reason: 'the list has not heard');
    chat.answer(DraftSaveResult.tooLong);
    expect(chat.state.text, 'long');

    chat.enter();
    chat.type('one two');
    expect(chat.state.notice, isNull, reason: 'that is what is stored');
    chat.type('lon');
    chat.wait(DraftSaveTimes.pause);
    chat.saved();
    expect(chat.state.notice, isNull);
  });

  _test('the same text comes back: too long, and it says so again', (chat) {
    chat.opened();
    chat.commands;
    for (var time = 0; time < 2; time += 1) {
      chat.type('long');
      chat.wait(DraftSaveTimes.pause);
      expect(chat.commands, ['save 1 "long"']);
      chat.answer(DraftSaveResult.tooLong);
      expect(chat.state.notice, ComposerNotice.tooLong);
      chat.type('');
      expect(chat.state.notice, isNull);
    }
  });

  _test('an empty box is never too long', (chat) {
    chat.opened('one');
    chat.type('long');
    chat.wait(DraftSaveTimes.pause);
    chat.answer(DraftSaveResult.tooLong);
    chat.type('');
    expect(chat.state.notice, isNull);
    chat.saved();
  });

  for (final box in ['', 'x']) {
    _test('too long, but the box holds "$box" by then: no line', (chat) {
      chat.opened();
      chat.commands;
      chat.type('long');
      chat.wait(DraftSaveTimes.pause);
      chat.type(box);
      chat.answer(DraftSaveResult.tooLong);
      expect(chat.state.notice, isNull);
      chat.commands;
      // The answer was about the other text only.
      chat.type('long');
      chat.wait(DraftSaveTimes.pause);
      expect(chat.commands, ['save 1 "long"']);
      chat.answer(DraftSaveResult.tooLong);
      expect(chat.state.notice, ComposerNotice.tooLong);
    });
  }

  group('sending', () {
    _test('DT-49 waits for a save under way, and nothing is saved again', (
      chat,
    ) {
      chat.opened();
      chat.commands;
      chat.type('one');
      chat.wait(DraftSaveTimes.pause);
      chat.type('one two ');
      final result = chat.send('one two ');
      expect(chat.state.sending, isTrue);
      expect(chat.send('one two ')(), isA<SendSkipped>());
      expect(chat.commands, ['save 1 "one"']);
      chat.saved();
      expect(chat.commands, ['send 1 s-1 "one two "']);
      chat.waitLong();
      chat.answer(_sent);
      chat.waitLong();
      expect(result(), isA<SendSucceeded>());
      expect(chat.state.text, isEmpty);
      chat.leave();
      expect(chat.commands, isEmpty);
      expect(chat.inMemory, isFalse);
    });

    _test('DT-52 what was typed behind it is saved, under the next id', (chat) {
      chat.opened();
      chat.commands;
      chat.type('one');
      chat.send('one');
      chat.type('one two');
      chat.toBackground();
      chat.waitLong();
      expect(chat.commands, ['send 1 s-1 "one"'], reason: 'nothing between');
      chat.answer(_sent);
      expect(chat.state.text, ' two');
      expect(chat.commands, ['save 1 " two"']);
      chat.saved();
      chat.send(' two');
      expect(chat.commands, ['send 1 s-2 " two"']);
      chat.answer(const DraftSent(nextSendId: 's-3', draftKept: false));
      expect(chat.state.text, isEmpty);
    });

    _test('text changed during it is kept whole and saved', (chat) {
      chat.opened();
      chat.type('one');
      chat.send('one');
      chat.type('');
      chat.type('one more');
      chat.commands;
      chat.answer(_sent);
      expect(chat.state.text, 'one more');
      expect(chat.commands, ['save 1 "one more"']);
      chat.saved();
    });

    _test('text left behind by a closed chat is announced', (chat) {
      chat.opened();
      chat.type('one');
      chat.send('one');
      chat.type('one two');
      chat.leave();
      chat.commands;
      chat.answer(_sent);
      expect(chat.commands, ['leave 1 " two"']);
      chat.saved();
    });

    for (final (name, box, saved) in [
      ('an empty box too', 'one', ''),
      ('the rest', 'one two', ' two'),
    ]) {
      _test('another text still stored: $name is saved over it', (chat) {
        chat.opened();
        chat.type('one');
        chat.send('one');
        chat.type(box);
        chat.commands;
        chat.answer(const DraftSent(nextSendId: 's-2', draftKept: true));
        expect(chat.commands, ['save 1 "$saved"']);
        // Also when it fails and the chat is left meanwhile.
        chat.answer(_failure);
        expect(chat.state.notice, ComposerNotice.notSaved);
        chat.leave();
        expect(chat.commands, ['leave 1 "$saved"']);
        chat.saved();
      });
    }

    _test('surely not sent: the text is saved and goes out with the id of the '
        'answer', (chat) {
      chat.opened();
      chat.typeAndSave('one');
      chat.commands;
      final result = chat.send('one');
      chat.answer(const DraftNotSent(sendId: 's-9'));
      expect((result() as SendFailed?)?.failure.code, RelayErrorCode.storage);
      expect(chat.state.failure, isNotNull);
      expect(chat.state.takesText, isTrue);
      expect(chat.commands, ['send 1 s-1 "one"', 'save 1 "one"']);
      chat.saved();
      chat.send('one');
      expect(chat.commands, ['send 1 s-9 "one"']);
    });

    _test('never handed over: saving goes on, and the id stays', (chat) {
      chat.opened();
      chat.type('one');
      chat.commands;
      final result = chat.send('one');
      chat.answer(const DraftSendNotReached());
      expect(result(), isA<SendFailed>());
      expect(chat.commands, ['send 1 s-1 "one"', 'save 1 "one"']);
      chat.saved();
      chat.send('one');
      expect(chat.commands, ['send 1 s-1 "one"']);
    });

    _test('not accepted: the text stays and Send works', (chat) {
      chat.opened();
      chat.type('one');
      final result = chat.send('one');
      chat.answer(const DraftNotAccepted());
      expect(result(), isA<SendFailed>());
      expect(chat.state.text, 'one');
      expect(chat.state.takesText, isTrue);
      expect(chat.state.sending, isFalse);
    });
  });

  group('DT-54 a send without a certain answer', () {
    for (final (name, answer) in [
      ('unknown', const DraftSendUnknown()),
      ('no answer', const DraftSendNoAnswer()),
    ]) {
      _test('$name: the box holds, and nothing is saved before the repeat with '
          'the same text and id', (chat) {
        chat.opened();
        chat.typeAndSave('one');
        chat.commands;
        final result = chat.send('one');
        chat.type('one two');
        chat.answer(answer);
        expect(result(), isA<SendUnanswered>());
        expect(chat.state.notice, ComposerNotice.sendUnanswered);
        expect(chat.state.takesText, isFalse);
        expect(chat.state.sending, isFalse);
        expect(chat.state.failure, isNull);
        expect(chat.send('one two')(), isA<SendSkipped>());
        // What the keyboard still handed over stays too.
        chat.type('one two three');
        chat.toBackground();
        chat.waitLong();
        expect(chat.commands, ['send 1 s-1 "one"']);

        final repeated = chat.tryAgain();
        chat.tryAgain();
        expect(chat.state.tryingAgain, isTrue);
        expect(chat.state.takesText, isFalse);
        expect(chat.commands, ['send 1 s-1 "one"']);
        chat.answer(_sent);
        expect(repeated(), isA<SendSucceeded>());
        expect(chat.state.text, ' two three');
        expect(chat.state.takesText, isTrue);
        expect(chat.state.notice, isNull);
        expect(chat.commands, ['save 1 " two three"']);
        chat.saved();
        chat.send(' two three');
        expect(chat.commands, ['send 1 s-2 " two three"']);
      });
    }

    _test('unknown: leaving tells the list once, and survives it', (chat) {
      chat.opened();
      chat.typeAndSave('one');
      chat.send('one');
      chat.answer(const DraftSendUnknown());
      chat.commands;
      chat.leave();
      expect(chat.commands, ['leave 1 "one"']);
      chat.answer(DraftSaveResult.sendUnanswered);
      chat.toBackground();
      chat.enter();
      chat.leave();
      expect(chat.commands, isEmpty);
      expect(chat.state.notice, ComposerNotice.sendUnanswered);
      expect(chat.state.text, 'one');

      chat.tryAgain();
      expect(chat.commands, ['send 1 s-1 "one"']);
      chat.answer(_sent);
      expect(chat.inMemory, isFalse);
    });

    _test('no answer: leaving saves nothing at all', (chat) {
      chat.opened();
      chat.typeAndSave('one');
      chat.commands;
      chat.send('one');
      chat.type('one two');
      chat.leave();
      chat.answer(const DraftSendNoAnswer());
      chat.toBackground();
      chat.enter();
      chat.leave();
      chat.waitLong();
      expect(chat.commands, ['send 1 s-1 "one"']);
      expect(chat.state.text, 'one two');
      chat.tryAgain();
      chat.answer(_sent);
      expect(chat.commands, ['send 1 s-1 "one"', 'leave 1 " two"']);
      chat.saved();
    });

    _test('the last answer decides: unknown, then none', (chat) {
      chat.opened();
      chat.typeAndSave('one');
      chat.send('one');
      chat.answer(const DraftSendUnknown());
      chat.tryAgain();
      chat.answer(const DraftSendNoAnswer());
      chat.commands;
      chat.leave();
      expect(chat.commands, isEmpty);
    });

    for (final (name, first, commands) in [
      ('unknown', const DraftSendUnknown(), ['leave 1 "one"']),
      ('no answer', const DraftSendNoAnswer(), <String>[]),
    ]) {
      _test('a repeat that did nothing takes back no "$name"', (chat) {
        chat.opened();
        chat.typeAndSave('one');
        chat.send('one');
        chat.answer(first);
        final repeated = chat.tryAgain();
        chat.answer(const DraftSendNotReached());
        expect(repeated(), isA<SendUnanswered>());
        expect(chat.state.notice, ComposerNotice.sendUnanswered);
        expect(chat.state.tryingAgain, isFalse);
        expect(chat.state.takesText, isFalse);
        expect(chat.state.failure, isNull);
        chat.commands;
        chat.leave();
        expect(chat.commands, commands);
        if (commands.isNotEmpty) chat.answer(DraftSaveResult.sendUnanswered);
        chat.tryAgain();
        expect(chat.commands, ['send 1 s-1 "one"']);
      });
    }

    _test('a repeat that is surely not sent frees the box', (chat) {
      chat.opened();
      chat.type('one');
      chat.send('one');
      chat.answer(const DraftSendNoAnswer());
      final repeated = chat.tryAgain();
      chat.commands;
      chat.answer(const DraftNotSent(sendId: 's-1'));
      expect(repeated(), isA<SendFailed>());
      expect(chat.state.takesText, isTrue);
      expect(chat.state.notice, isNull);
      expect(chat.commands, ['save 1 "one"']);
    });
  });

  group('the engine has forgotten the owner', () {
    _test('a save opens again, keeps the box and saves it', (chat) {
      chat.opened('stored');
      chat.type('mine');
      chat.commands;
      chat.toBackground();
      chat.answer(DraftSaveResult.notOpen);
      expect(chat.commands, ['save 1 "mine"', 'open']);
      chat.opened('other', 2, 's-5');
      expect(chat.state.text, 'mine');
      expect(chat.commands, ['save 2 "mine"']);
      chat.saved();
      chat.send('mine');
      expect(chat.commands, ['send 2 s-5 "mine"']);
    });

    _test('the failed save was stored after all: the line goes', (chat) {
      chat.opened();
      chat.type('one');
      chat.toBackground();
      chat.answer(_failure);
      expect(chat.state.notice, ComposerNotice.notSaved);
      chat.toBackground();
      chat.answer(DraftSaveResult.notOpen);
      chat.commands;
      chat.opened('one', 2, 's-5');
      expect(chat.state.notice, isNull);
      expect(chat.commands, isEmpty);

      // Much later it is forgotten once more: that is no failure.
      chat.type('one two');
      chat.toBackground();
      chat.answer(DraftSaveResult.notOpen);
      expect(chat.state.notice, isNull);
      expect(chat.commands, ['save 2 "one two"', 'open']);
      chat.opened('one', 3, 's-6');
      chat.saved();
    });

    _test('a failed leaving save was stored after all: the list hears of it', (
      chat,
    ) {
      chat.opened();
      chat.type('one');
      chat.leave();
      chat.answer(_failure);
      chat.toBackground();
      chat.answer(DraftSaveResult.notOpen);
      chat.commands;
      chat.opened('one', 2, 's-5');
      expect(chat.commands, ['leave 2 "one"']);
      chat.saved();
    });

    _test('leaving still tells the list', (chat) {
      chat.opened();
      chat.type('one');
      chat.leave();
      chat.answer(DraftSaveResult.notOpen);
      chat.commands;
      chat.opened('', 2);
      expect(chat.commands, ['leave 2 "one"']);
      chat.saved();
    });

    _test('opening again fails: the box stays open and says "not saved"', (
      chat,
    ) {
      chat.opened();
      chat.type('one');
      chat.toBackground();
      chat.answer(DraftSaveResult.notOpen);
      chat.answer(_failure);
      expect(chat.state.notice, ComposerNotice.notSaved);
      expect(chat.state.takesText, isTrue);
      expect(chat.state.text, 'one');
      chat.commands;
      chat.toBackground();
      expect(chat.commands, ['open']);
      chat.opened('', 2);
      expect(chat.commands, ['save 2 "one"']);
      chat.saved();
      expect(chat.state.notice, isNull);
    });

    _test('a refusal right after opening counts as a failure', (chat) {
      chat.opened();
      chat.type('one');
      chat.commands;
      chat.toBackground();
      chat.answer(DraftSaveResult.notOpen);
      chat.opened('', 2);
      chat.answer(DraftSaveResult.notOpen);
      expect(chat.commands, ['save 1 "one"', 'open', 'save 2 "one"']);
      expect(chat.state.notice, ComposerNotice.notSaved);
    });

    _test('a first send opens again and goes out with the new id', (chat) {
      chat.opened();
      chat.type('one');
      chat.commands;
      final result = chat.send('one');
      chat.answer(const DraftSendNotOpen());
      chat.opened('', 2, 's-5');
      expect(chat.commands, ['send 1 s-1 "one"', 'open', 'send 2 s-5 "one"']);
      chat.answer(_sent);
      expect(result(), isA<SendSucceeded>());
    });

    _test('a first send that can not open again has failed', (chat) {
      chat.opened();
      chat.type('one');
      final result = chat.send('one');
      chat.answer(const DraftSendNotOpen());
      chat.answer(_failure);
      expect(result(), isA<SendFailed>());
      expect(chat.state.text, 'one');
      expect(chat.state.takesText, isTrue);
      chat.answer(_failure);
      expect(chat.state.notice, ComposerNotice.notSaved);
    });

    for (final (name, first) in [
      ('unknown', const DraftSendUnknown()),
      ('no answer', const DraftSendNoAnswer()),
    ]) {
      _test('after "$name" the repeat with the OLD id is the first command of '
          'the new owner', (chat) {
        chat.opened();
        chat.typeAndSave('one');
        chat.send('one');
        chat.type('one two');
        chat.answer(first);
        chat.commands;
        chat.tryAgain();
        chat.answer(const DraftSendNotOpen());
        chat.toBackground();
        chat.opened('one', 2, 's-5');
        expect(chat.commands, ['send 1 s-1 "one"', 'open', 'send 2 s-1 "one"']);

        // The new owner knows nothing of it, so leaving saves nothing.
        chat.answer(const DraftSendNotReached());
        chat.leave();
        chat.toBackground();
        expect(chat.commands, isEmpty);
        chat.tryAgain();
        expect(chat.commands, ['send 2 s-1 "one"']);
        chat.answer(const DraftSent(nextSendId: 's-6', draftKept: false));
        expect(chat.commands, ['leave 2 " two"']);
        chat.saved();
      });
    }

    _test('a repeat that can not open again still holds, and saves nothing', (
      chat,
    ) {
      chat.opened();
      chat.typeAndSave('one');
      chat.send('one');
      chat.answer(const DraftSendUnknown());
      final repeated = chat.tryAgain();
      chat.answer(const DraftSendNotOpen());
      chat.answer(_failure);
      expect(repeated(), isA<SendUnanswered>());
      expect(chat.state.notice, ComposerNotice.sendUnanswered);
      chat.commands;
      chat.leave();
      chat.toBackground();
      expect(chat.commands, isEmpty);
      chat.tryAgain();
      chat.opened('one', 2, 's-5');
      expect(chat.commands, ['open', 'send 2 s-1 "one"']);
    });

    _test('heard on leaving an unknown send: nothing before the repeat', (
      chat,
    ) {
      chat.opened();
      chat.typeAndSave('one');
      chat.send('one');
      chat.answer(const DraftSendUnknown());
      chat.commands;
      chat.leave();
      chat.answer(DraftSaveResult.notOpen);
      chat.toBackground();
      expect(chat.commands, ['leave 1 "one"']);
      chat.tryAgain();
      chat.opened('one', 2, 's-5');
      expect(chat.commands, ['open', 'send 2 s-1 "one"']);
    });
  });

  group('stops for good', () {
    void expectStopped(_Chat chat) {
      chat.commands;
      expect(chat.state.takesText, isFalse);
      chat.type('more');
      chat.toBackground();
      chat.waitLong();
      expect(chat.send('more')(), isA<SendSkipped>());
      expect(chat.tryAgain()(), isA<SendSkipped>());
      chat.leave();
      expect(chat.commands, isEmpty);
      expect(chat.inMemory, isFalse);
    }

    _test('a save that another owner replaced', (chat) {
      chat.opened();
      chat.type('one');
      chat.toBackground();
      chat.answer(DraftSaveResult.replaced);
      expect(chat.state.notice, ComposerNotice.notSaved);
      expectStopped(chat);
    });

    _test('a save of an ended session', (chat) {
      chat.opened();
      chat.type('one');
      chat.toBackground();
      chat.answer(DraftSaveResult.sessionEnded);
      expect(chat.state.notice, isNull);
      expectStopped(chat);
    });

    for (final (name, answer) in [
      ('another owner replaced', const DraftSendReplaced()),
      ('an ended session refused', const DraftSendSessionEnded()),
    ]) {
      _test('a send that $name', (chat) {
        chat.opened();
        chat.type('one');
        final result = chat.send('one');
        chat.answer(answer);
        expect(result(), isA<SendSkipped>());
        expect(chat.state.sending, isFalse);
        expectStopped(chat);
      });

      _test('a repeat that $name', (chat) {
        chat.opened();
        chat.type('one');
        chat.send('one');
        chat.answer(const DraftSendUnknown());
        chat.tryAgain();
        chat.answer(answer);
        expectStopped(chat);
      });
    }
  });

  // An answer may come late, or never when the engine was stopped.
  group('DT-57 the account ends', () {
    for (final (name, start, answers) in [
      (
        'open',
        (_Chat chat) {},
        [
          OpenedDraft(ticket: BigInt.one, text: 'old secret', sendId: 's-1'),
          const RelayFailure(RelayErrorCode.notSignedIn),
        ],
      ),
      (
        'save',
        (_Chat chat) {
          chat.opened();
          chat.type('old secret');
          chat.toBackground();
        },
        [
          DraftSaveResult.saved,
          DraftSaveResult.notOpen,
          DraftSaveResult.sessionEnded,
        ],
      ),
      (
        'send',
        (_Chat chat) {
          chat.opened();
          chat.type('old secret');
          chat.send('old secret');
        },
        const [
          DraftSent(nextSendId: 's-9', draftKept: true),
          DraftNotSent(sendId: 's-9'),
          DraftSendUnknown(),
        ],
      ),
    ]) {
      for (final (index, answer) in answers.indexed) {
        _test('while a $name has no answer: the next box does not wait, and '
            'late answer $index does not reach it', (chat) {
          start(chat);
          final old = chat.engine._asked!;
          chat.engine._asked = null;
          chat.commands;

          chat.providers.invalidate(composerProvider);
          chat._pump();
          expect(chat.commands, ['open']);
          chat.opened('', 7, 's-70');
          chat.type('new');
          answer is RelayFailure
              ? old.completeError(answer)
              : old.complete(answer);
          chat._pump();

          expect(chat.state.text, 'new');
          expect(chat.state.takesText, isTrue);
          expect(chat.state.notice, isNull);
          expect(chat.state.failure, isNull);
          expect(chat.commands, isEmpty);
          chat.send('new');
          expect(chat.commands, ['send 7 s-70 "new"']);
        });
      }
    }

    _test('a send still open is given up at once, and nothing is saved', (
      chat,
    ) {
      chat.opened();
      chat.type('old secret');
      final result = chat.send('old secret');
      chat.type('old secret, more');
      chat.commands;
      chat._screen!.close();
      chat.providers.invalidate(composerProvider);
      chat._pump();
      expect(result(), isA<SendSkipped>());
      expect(chat.inMemory, isFalse);
      chat.toBackground();
      chat.waitLong();
      expect(chat.commands, isEmpty);
    });

    _test('nothing typed before it is saved afterwards', (chat) {
      chat.opened();
      chat.type('old secret');
      chat.commands;
      chat.providers.invalidate(composerProvider);
      chat._pump();
      chat.waitLong();
      chat.toBackground();
      expect(chat.commands, ['open']);
      chat.opened();
      expect(chat.state.text, isEmpty);
    });
  });

  group('whether the box can go (ADR-063)', () {
    _test('it can before it was opened, and with stored text', (chat) {
      expect(chat.settled, isTrue);
      chat.opened('stored');
      expect(chat.settled, isTrue);
    });

    _test('it can when the text could not be read: it holds none', (chat) {
      chat.answer(_failure);
      expect(chat.settled, isTrue);
    });

    _test('typed text holds it until its save was answered', (chat) {
      chat.opened();
      chat.type('one');
      expect(chat.settled, isFalse);
      chat.toBackground();
      expect(chat.engine.waits, isTrue);
      expect(chat.settled, isFalse);
      chat.saved();
      expect(chat.settled, isTrue);
    });

    _test('text typed during a save holds it until that is saved too', (chat) {
      chat.opened();
      chat.type('one');
      chat.toBackground();
      chat.type('one two');
      chat.saved();
      expect(chat.settled, isFalse);
      chat.wait(DraftSaveTimes.pause);
      chat.saved();
      expect(chat.settled, isTrue);
    });

    _test('back to the stored text during a save, that save still counts', (
      chat,
    ) {
      chat.opened('one');
      chat.type('one two');
      chat.toBackground();
      chat.type('one');
      expect(chat.settled, isFalse);
      chat.saved();
      expect(chat.settled, isFalse, reason: '"one two" is stored now');
      chat.toBackground();
      chat.saved();
      expect(chat.settled, isTrue);
    });

    _test('back to the stored text without a save, it can go', (chat) {
      chat.opened('one');
      chat.type('one two');
      chat.type('one');
      expect(chat.settled, isTrue);
      expect(chat.commands, ['open']);
    });

    _test('a failed save holds it, also of an emptied box', (chat) {
      chat.opened('one');
      chat.type('');
      chat.answer(_failure);
      expect(chat.settled, isFalse);
      expect(chat.state.notice, ComposerNotice.notSaved);
      chat.toBackground();
      chat.saved();
      expect(chat.settled, isTrue);
    });

    _test('the next visit still knows of a failed save', (chat) {
      chat.opened();
      chat.type('one');
      chat.leave();
      chat.answer(_failure);
      chat.enter();
      expect(chat.settled, isFalse);
      chat.toBackground();
      chat.saved();
      expect(chat.settled, isTrue);
    });

    _test('a text too long to be kept holds it until it is shorter', (chat) {
      chat.opened('one');
      chat.type('too long');
      chat.wait(DraftSaveTimes.pause);
      chat.answer(DraftSaveResult.tooLong);
      expect(chat.settled, isFalse);
      chat.type('one');
      expect(chat.settled, isTrue);
    });

    _test('a send holds it, also while nobody knows its end', (chat) {
      chat.opened();
      chat.typeAndSave('one');
      chat.send('one');
      expect(chat.settled, isFalse);
      chat.answer(const DraftSendUnknown());
      expect(chat.settled, isFalse);
      chat.tryAgain();
      expect(chat.settled, isFalse);
      chat.answer(_sent);
      expect(chat.settled, isTrue);
      expect(chat.state.text, isEmpty);
    });
  });

  test('its state shows no text (SEC-001)', () {
    const state = ComposerState(
      text: 'Secret',
      submitted: 'Secret',
      takesText: true,
      notice: ComposerNotice.notSaved,
    );
    expect('$state', isNot(contains('Secret')));
  });
}
