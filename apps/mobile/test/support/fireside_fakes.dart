import 'dart:async';

import 'package:flutter_riverpod/misc.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/campfire/application/campfire_providers.dart';
import 'package:relay/features/campfire/application/fireside_providers.dart';
import 'package:relay/features/campfire/data/fireside_repository.dart';
import 'package:relay/features/campfire/domain/fireside_models.dart';

import 'campfire_fakes.dart';

/// In-memory Fireside repository behaving like the Rust engine.
class FakeFiresideRepository implements FiresideRepository {
  final Map<String, FiresideQuestion> questions = {
    '2026-12-30': const FiresideQuestion(first: 'tea', second: 'coffee'),
    '2026-12-31': const FiresideQuestion(first: 'mountains', second: 'sea'),
    '2027-01-01': const FiresideQuestion(
      first: 'early morning',
      second: 'late night',
    ),
  };

  final Map<(String, String), FiresideAnswers> stored = {};
  final Set<String> blockedChats = {};
  bool cannotShare = false;
  bool silent = false;

  Object? answerFailure;
  Object? answersFailure;
  Completer<void>? answerGate;
  Completer<void>? answersGate;

  final List<({String conversationId, String day, FiresidePick choice})>
  answerCalls = [];
  int answersCalls = 0;

  final StreamController<(String, String)?> _changes =
      StreamController.broadcast(sync: true);

  void setAnswers(
    String conversationId,
    String day, {
    FiresidePick? mine,
    FiresidePick? theirs,
  }) {
    stored[(conversationId, day)] = FiresideAnswers(mine: mine, theirs: theirs);
    _changes.add((conversationId, day));
  }

  void notifyAll() => _changes.add(null);

  @override
  FiresideQuestion question(String day) {
    final parsed = firesideParseDay(day);
    if (parsed == null || parsed.year < 2026 || parsed.year > 2199) {
      throw const RelayFailure(RelayErrorCode.invalidInput);
    }
    return questions[day] ??
        const FiresideQuestion(first: 'mountains', second: 'sea');
  }

  @override
  Future<FiresideAnswerResult> answer(
    String conversationId,
    String day,
    FiresidePick choice,
  ) async {
    answerCalls.add((conversationId: conversationId, day: day, choice: choice));
    await answerGate?.future;
    if (answerFailure case final failure?) throw failure;
    if (cannotShare || blockedChats.contains(conversationId)) {
      return FiresideAnswerResult.cannotShare;
    }
    final existing = stored[(conversationId, day)];
    if (existing?.mine != null) {
      return FiresideAnswerResult.alreadyAnswered;
    }
    stored[(conversationId, day)] = FiresideAnswers(
      mine: choice,
      theirs: existing?.theirs,
    );
    _changes.add((conversationId, day));
    return FiresideAnswerResult.sent;
  }

  @override
  Future<FiresideAnswers> answers(String conversationId, String day) async {
    answersCalls += 1;
    await answersGate?.future;
    if (answersFailure case final failure?) throw failure;
    return stored[(conversationId, day)] ?? const FiresideAnswers();
  }

  @override
  Stream<FiresideAnswers> watchAnswers(String conversationId, String day) =>
      Stream.multi((listener) {
        var active = true;
        Future<void> emit() async {
          if (!active || silent) return;
          try {
            final value = await answers(conversationId, day);
            if (active) listener.add(value);
          } on Object catch (error, stackTrace) {
            if (active) listener.addError(error, stackTrace);
          }
        }

        unawaited(emit());
        final subscription = _changes.stream.listen((event) {
          if (event == null ||
              (event.$1 == conversationId && event.$2 == day)) {
            unawaited(emit());
          }
        });
        listener.onCancel = () async {
          active = false;
          await subscription.cancel();
        };
      });

  @override
  String dayId(DateTime day) {
    String two(int value) => value.toString().padLeft(2, '0');
    final local = day.toLocal();
    return '${local.year}-${two(local.month)}-${two(local.day)}';
  }
}

List<Override> firesideOverrides(
  FakeFiresideRepository repository, {
  DateTime Function()? clock,
  (String?, String?)? account,
  bool includeClock = true,
}) => [
  firesideRepositoryProvider.overrideWithValue(repository),
  if (includeClock)
    campfireClockProvider.overrideWithValue(clock ?? () => firesideDay),
  if (account != null) firesideAccountProvider.overrideWithValue(account),
];

/// Default day used by Campfire/Fireside tests (`2026-12-31`).
const String firesideTodayId = '2026-12-31';

DateTime get firesideDay => campfireDay;
