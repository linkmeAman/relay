import 'dart:typed_data';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../domain/taste_models.dart';

/// The Memes area as the app sees it. The implementation sits on the Rust
/// engine (ADR-021); Dart never talks to the server itself.
///
/// Every call throws `RelayFailure`. A change made for an old
/// [TasteMembership.generation] throws one with `RelayErrorCode.stale`: read
/// [access] again and let the person decide.
abstract class TasteRepository {
  /// Asks the server. A server without Memes answers [TasteUnavailable].
  Future<TasteAccess> access();

  /// Joins, or stores that the person is not an adult; [profile] is then not
  /// sent. Returns the new state, also when another device joined before.
  Future<TasteAccess> join({
    required String? after,
    required bool adult,
    required bool introductions,
    required TasteProfile? profile,
  });

  Future<TasteMembership> updateProfile(
    TasteMembership membership,
    TasteProfile profile,
  );
  Future<TasteMembership> setPaused(TasteMembership membership, bool paused);
  Future<TasteMembership> setIntroductions(
    TasteMembership membership,
    bool introductions,
  );

  /// Leaves, and clears everything about Memes on this phone once the server
  /// confirmed it. Chats and blocks stay.
  Future<void> leave(String membershipId);

  /// The whole deck in order: from the server, or what this phone kept when
  /// the server can't be reached.
  Future<List<TasteCard>> deck(String membershipId);

  /// The picture of a card, from this phone or the server.
  Future<Uint8List> picture(String hash);

  /// Every answer of this person, with the ones not sent yet.
  Future<List<TasteCardAnswer>> answers(String membershipId);

  /// Keeps the answer on this phone and returns; sending goes on by itself.
  Future<void> answer(String membershipId, TasteCardAnswer answer);

  /// Whether answers wait on this phone to be sent.
  Stream<bool> watchUnsent();

  /// Tries again now to send what waits.
  Future<void> flush();

  Future<TasteIntroductionState> introduction();

  /// Returns the chat when both are interested, and null otherwise. It never
  /// says why.
  Future<String?> reply(String introductionId, IntroductionReply reply);

  /// Also blocks the other person.
  Future<void> report(String introductionId, TasteReportReason reason);
}

final tasteRepositoryProvider = Provider<TasteRepository>(
  (ref) => throw UnimplementedError(
    'TasteRepository is provided by bootstrap when the Memes build switch is on',
  ),
);
