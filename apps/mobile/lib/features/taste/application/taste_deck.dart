import '../../../core/errors/relay_failure.dart';
import '../domain/taste_models.dart';

sealed class TasteDeckState {
  const TasteDeckState();
}

final class TasteDeckLoading extends TasteDeckState {
  const TasteDeckLoading();
}

final class TasteDeckFailed extends TasteDeckState {
  const TasteDeckFailed(this.failure);

  final RelayFailure failure;
}

/// The cards in order and this person's answers to them. Answers to cards that
/// are no longer in the deck count nowhere, as on the server (ADR-065).
final class TasteDeck extends TasteDeckState {
  TasteDeck({
    required List<TasteCard> cards,
    required Map<String, TasteCardAnswer> answers,
    this.last,
    this.unkept = false,
  }) : cards = List.unmodifiable(cards),
       answers = Map.unmodifiable(answers);

  final List<TasteCard> cards;

  /// By card ID.
  final Map<String, TasteCardAnswer> answers;

  /// The latest step on this screen: an answer, or [TasteAnswer.none] after it
  /// was undone. Null before the first one.
  final TasteCardAnswer? last;

  /// Whether this phone could not even keep the latest answers.
  final bool unkept;

  /// The cards without an answer, the one on top first.
  late final List<TasteCard> open = [
    for (final card in cards)
      if ((answers[card.id]?.answer ?? TasteAnswer.none) == TasteAnswer.none)
        card,
  ];

  late final List<TasteCard> likes = [
    for (final card in cards)
      if (answers[card.id]?.answer == TasteAnswer.like) card,
  ];

  /// Set aside for now. They can come up again.
  late final List<TasteCard> skipped = [
    for (final card in cards)
      if (answers[card.id]?.answer == TasteAnswer.skip) card,
  ];

  TasteCard? get current => open.firstOrNull;
  TasteCard? get next => open.length > 1 ? open[1] : null;
  bool get finished => open.isEmpty;
  bool get started => open.length < cards.length;

  /// 1-based number of the card on top; stays at the last when finished.
  int get position => finished ? cards.length : cards.length - open.length + 1;

  bool get canUndo => last != null && last!.answer != TasteAnswer.none;

  int count(TasteAnswer answer) =>
      cards.where((card) => answers[card.id]?.answer == answer).length;
  int toneCount(TasteTone tone) =>
      cards.where((card) => answers[card.id]?.tone == tone).length;

  /// Likes and "not for me" together, as they count towards [neededAnswers].
  late final int answered = likes.length + count(TasteAnswer.pass);

  TasteDeck copyWith({
    List<TasteCard>? cards,
    Map<String, TasteCardAnswer>? answers,
    TasteCardAnswer? Function()? last,
    bool? unkept,
  }) => TasteDeck(
    cards: cards ?? this.cards,
    answers: answers ?? this.answers,
    last: last == null ? this.last : last(),
    unkept: unkept ?? this.unkept,
  );
}
