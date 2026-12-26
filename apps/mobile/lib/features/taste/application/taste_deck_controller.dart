import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/errors/relay_failure.dart';
import '../data/taste_repository.dart';
import '../domain/taste_models.dart';
import 'taste_access_controller.dart';
import 'taste_deck.dart';
import 'taste_result.dart';
import 'taste_unsaved.dart';

/// The server picks the deck by the language in the profile, so another
/// language is another deck.
typedef TasteDeckKey = ({String membershipId, String language});

extension TasteMembershipDeck on TasteMembership {
  TasteDeckKey get deckKey => (membershipId: id, language: profile.language);
}

final tasteDeckProvider = NotifierProvider.autoDispose
    .family<TasteDeckController, TasteDeckState, TasteDeckKey>(
      TasteDeckController.new,
    );

class TasteDeckController extends Notifier<TasteDeckState> {
  TasteDeckController(this._key);

  final TasteDeckKey _key;

  /// Counts restarts: a late answer of an old account changes nothing.
  int _generation = 0;

  /// What the phone has not kept yet; see [TasteUnsaved.answersOf]. The answers
  /// go one by one, so that they arrive in order.
  late Map<String, TasteCardAnswer> _waiting;
  Future<RelayFailure?>? _keeping;

  @override
  TasteDeckState build() {
    ref.watch(tasteRepositoryProvider);
    ref.onDispose(() => _generation += 1);
    _waiting = ref
        .watch(tasteUnsavedProvider(ref.watch(tasteAccountProvider)))
        .answersOf(_key.membershipId);
    _keeping = null;
    unawaited(_load());
    return const TasteDeckLoading();
  }

  Future<void> _load() async {
    final generation = ++_generation;
    final repository = ref.read(tasteRepositoryProvider);
    try {
      final cards = await repository.deck(_key.membershipId);
      final answers = await repository.answers(_key.membershipId);
      if (generation != _generation) return;
      state = TasteDeck(
        cards: cards,
        answers: {
          for (final answer in answers) answer.cardId: answer,
          ..._waiting,
        },
        unkept: _waiting.isNotEmpty,
      );
      if (_waiting.isNotEmpty) unawaited(_keep());
    } on Object catch (error) {
      if (generation != _generation) return;
      final failure = tasteFailure(error);
      state = TasteDeckFailed(failure);
      _checkAccess(failure);
    }
  }

  void _checkAccess(RelayFailure failure) {
    if (tasteIsOutdated(failure)) {
      unawaited(ref.read(tasteAccessProvider.notifier).refresh());
    }
  }

  /// Loads again after an error.
  void reload() {
    if (state is! TasteDeckFailed) return;
    state = const TasteDeckLoading();
    unawaited(_load());
  }

  /// Looks for new cards, and for answers given on another device.
  Future<void> refresh() async {
    final before = state;
    if (before is! TasteDeck) return reload();
    final generation = _generation;
    final repository = ref.read(tasteRepositoryProvider);
    final List<TasteCard> cards;
    final List<TasteCardAnswer> answers;
    try {
      cards = await repository.deck(_key.membershipId);
      answers = await repository.answers(_key.membershipId);
    } on Object {
      return;
    }
    if (generation != _generation) return;
    final deck = state as TasteDeck;
    state = deck.copyWith(
      cards: cards,
      answers: {
        ...deck.answers,
        for (final answer in answers) answer.cardId: answer,
        // What was answered here meanwhile is newer than what was read, and so
        // is what still waits.
        for (final MapEntry(:key, :value) in deck.answers.entries)
          if (!identical(before.answers[key], value)) key: value,
        ..._waiting,
      },
    );
  }

  void answer(TasteAnswer answer) {
    if (state case TasteDeck(:final current?)) {
      final step = TasteCardAnswer(cardId: current.id, answer: answer);
      _set([step], last: step);
    }
  }

  /// Takes the latest answer back and returns what it was.
  TasteAnswer? undo() {
    if (state case final TasteDeck deck when deck.canUndo) {
      final step = TasteCardAnswer(
        cardId: deck.last!.cardId,
        answer: TasteAnswer.none,
      );
      _set([step], last: step);
      return deck.last!.answer;
    }
    return null;
  }

  /// Sets, changes or removes the word for the latest card, if it was liked.
  void toggleTone(TasteTone tone) {
    if (state case TasteDeck(
      last: TasteCardAnswer(
        :final cardId,
        answer: TasteAnswer.like,
        tone: final old,
      ),
    )) {
      final step = TasteCardAnswer(
        cardId: cardId,
        answer: TasteAnswer.like,
        tone: old == tone ? null : tone,
      );
      _set([step], last: step);
    }
  }

  /// Takes one answer back for good; the card comes up in the deck again.
  void takeBack(TasteCard card) =>
      _set([TasteCardAnswer(cardId: card.id, answer: TasteAnswer.none)]);

  /// Has every skipped card come up again. Nothing is left to undo then.
  void showSkipped() {
    if (state case TasteDeck(:final skipped)) {
      _set([
        for (final card in skipped)
          TasteCardAnswer(cardId: card.id, answer: TasteAnswer.none),
      ]);
    }
  }

  /// [last] is the step that can be undone from now on.
  void _set(List<TasteCardAnswer> answers, {TasteCardAnswer? last}) {
    final deck = state;
    if (deck is! TasteDeck) return;
    state = deck.copyWith(
      answers: {
        ...deck.answers,
        for (final answer in answers) answer.cardId: answer,
      },
      last: () => last,
    );
    for (final answer in answers) {
      // Removed first, so that it moves to the end of the queue.
      _waiting.remove(answer.cardId);
      _waiting[answer.cardId] = answer;
    }
    unawaited(_keep());
  }

  Future<RelayFailure?> _keep() => _keeping ??= _keepAll(_generation);

  Future<RelayFailure?> _keepAll(int generation) async {
    final repository = ref.read(tasteRepositoryProvider);
    final waiting = _waiting;
    // Somebody who leaves the area right after a swipe loses nothing (UIA-024).
    final kept = ref.keepAlive();
    RelayFailure? failure;
    while (waiting.isNotEmpty && failure == null) {
      final answer = waiting.values.first;
      try {
        await repository.answer(_key.membershipId, answer);
      } on Object catch (error) {
        failure = tasteFailure(error);
      }
      if (failure == null && identical(waiting[answer.cardId], answer)) {
        waiting.remove(answer.cardId);
      }
      if (generation != _generation) return null;
    }
    _keeping = null;
    if (state case final TasteDeck deck when deck.unkept != (failure != null)) {
      state = deck.copyWith(unkept: failure != null);
    }
    if (failure != null) _checkAccess(failure);
    kept.close();
    return failure;
  }

  /// Tries again now to keep and to send what waits.
  Future<TasteResult?> retry() async {
    final generation = _generation;
    var failure = _waiting.isEmpty ? null : await _keep();
    if (generation != _generation) return null;
    if (failure == null) {
      try {
        await ref.read(tasteRepositoryProvider).flush();
      } on Object catch (error) {
        failure = tasteFailure(error);
      }
      if (generation != _generation) return null;
    }
    return failure == null ? const TasteDone() : TasteFailed(failure);
  }
}

/// Whether answers have waited so long to be sent that it is worth a word.
final tasteUnsentProvider =
    NotifierProvider.autoDispose<TasteUnsentController, bool>(
      TasteUnsentController.new,
    );

class TasteUnsentController extends Notifier<bool> {
  /// Every answer waits for a moment; the note would only flicker.
  static const Duration patience = Duration(seconds: 3);

  @override
  bool build() {
    Timer? timer;
    final waiting = ref.watch(tasteRepositoryProvider).watchUnsent().listen((
      unsent,
    ) {
      if (unsent) {
        timer ??= Timer(patience, () => state = true);
      } else {
        timer?.cancel();
        timer = null;
        state = false;
      }
    }, onError: (Object _) {});
    ref.onDispose(() {
      timer?.cancel();
      unawaited(waiting.cancel());
    });
    return false;
  }
}
