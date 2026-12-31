import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../data/fireside_repository.dart';
import '../domain/fireside_models.dart';
import 'campfire_providers.dart';

/// Identifies a fireside question in one conversation on one day.
typedef FiresideKey = ({String conversationId, String day});

/// The signed-in account, overridden by bootstrap so account changes reset
/// fireside state without importing `auth/` (UIA-010, UIA-020).
final firesideAccountProvider = Provider<(String?, String?)?>((ref) => null);

/// Today's fireside day (`YYYY-MM-DD`), rolling over at local midnight or when
/// the device clock or time zone changes, like [campfireTodayProvider].
final firesideTodayProvider =
    NotifierProvider.autoDispose<FiresideToday, String>(FiresideToday.new);

class FiresideToday extends Notifier<String> {
  @override
  String build() {
    ref.watch(firesideAccountProvider);
    final repository = ref.watch(firesideRepositoryProvider);
    final clock = ref.watch(campfireClockProvider);
    final today = repository.dayId(clock());
    Timer? check;
    void wait() {
      final now = clock();
      final midnight = DateTime(
        now.year,
        now.month,
        now.day + 1,
      ).difference(now);
      const minute = Duration(minutes: 1);
      final delay = midnight < minute ? midnight : minute;
      check = Timer(delay.isNegative ? Duration.zero : delay, () {
        if (!ref.mounted) return;
        final next = repository.dayId(clock());
        if (next == state) {
          wait();
        } else {
          state = next;
          wait();
        }
      });
    }

    wait();
    ref.onDispose(() => check?.cancel());
    return today;
  }
}

/// Bumped when messages in a conversation change or an answer is sent, so
/// open cards and sheets re-query answers without cross-feature coupling.
final firesideChatSignalProvider = NotifierProvider.autoDispose
    .family<FiresideChatSignal, int, String>(
      (conversationId) => FiresideChatSignal(),
    );

class FiresideChatSignal extends Notifier<int> {
  @override
  int build() {
    ref.watch(firesideAccountProvider);
    return 0;
  }

  void bump() => state += 1;
}

/// The two choices for [day], or null when [day] is invalid.
final firesideQuestionProvider = Provider.autoDispose
    .family<FiresideQuestion?, String>((ref, day) {
      final repository = ref.watch(firesideRepositoryProvider);
      try {
        return repository.question(day);
      } on Object {
        return null;
      }
    });

typedef _AccountFiresideKey = ({
  (String?, String?)? account,
  String conversationId,
  String day,
});

/// Keyed by account so switching accounts drops the old account's cached
/// answers immediately while same-account refreshes update without flickering.
final _accountAnswersProvider = StreamProvider.autoDispose
    .family<FiresideAnswers, _AccountFiresideKey>((ref, key) {
      ref.watch(firesideChatSignalProvider(key.conversationId));
      return ref
          .watch(firesideRepositoryProvider)
          .watchAnswers(key.conversationId, key.day);
    }, retry: (_, _) => null);

/// The first answer of each person in a conversation for one day.
final firesideAnswersProvider = Provider.autoDispose
    .family<AsyncValue<FiresideAnswers>, FiresideKey>((ref, key) {
      final account = ref.watch(firesideAccountProvider);
      return ref.watch(
        _accountAnswersProvider((
          account: account,
          conversationId: key.conversationId,
          day: key.day,
        )),
      );
    });

/// Whether the result of a question was already read out, by the card or by
/// the sheet over it. Both watch it, so it lasts while one of them is there.
final firesideSpokenProvider = NotifierProvider.autoDispose
    .family<FiresideSpoken, void, FiresideKey>((key) => FiresideSpoken());

class FiresideSpoken extends Notifier<void> {
  bool _spoken = false;

  @override
  void build() {
    ref.watch(firesideAccountProvider);
    _spoken = false;
  }

  /// True for the first caller only. It changes no state, so a widget can ask
  /// while it builds.
  bool claim() {
    if (_spoken) return false;
    return _spoken = true;
  }
}

/// Reloads the answers stream of [key] for the current account.
void retryFiresideAnswers(WidgetRef ref, FiresideKey key) {
  final account = ref.read(firesideAccountProvider);
  ref.invalidate(
    _accountAnswersProvider((
      account: account,
      conversationId: key.conversationId,
      day: key.day,
    )),
  );
}

/// Sends fireside answers while tracking in-flight questions so double taps
/// send once and errors re-enable the buttons.
final firesideActionsProvider =
    NotifierProvider.autoDispose<
      FiresideActions,
      Map<FiresideKey, FiresidePick>
    >(FiresideActions.new);

class FiresideActions extends Notifier<Map<FiresideKey, FiresidePick>> {
  int _generation = 0;

  @override
  Map<FiresideKey, FiresidePick> build() {
    ref.watch(firesideAccountProvider);
    ref.watch(firesideRepositoryProvider);
    _generation += 1;
    return const {};
  }

  /// Sends [choice] for [day] in [conversationId]. Returns null when the same
  /// question already has a send in flight.
  Future<FiresideAnswerResult?> answer({
    required String conversationId,
    required String day,
    required FiresidePick choice,
  }) async {
    final key = (conversationId: conversationId, day: day);
    if (state.containsKey(key)) return null;
    final repository = ref.read(firesideRepositoryProvider);
    final generation = _generation;
    state = {...state, key: choice};
    try {
      final result = await repository.answer(conversationId, day, choice);
      if (ref.mounted && generation == _generation) {
        ref.read(firesideChatSignalProvider(conversationId).notifier).bump();
      }
      return result;
    } finally {
      if (ref.mounted && generation == _generation) {
        state = {...state}..remove(key);
      }
    }
  }
}
