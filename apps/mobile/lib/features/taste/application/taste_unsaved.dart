import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../domain/taste_models.dart';

/// The signed-in account: equal for the same one, also after a sign-out. The
/// session is another feature (UIA-010), so `app/` supplies it.
final tasteAccountProvider = Provider<Object>(
  (ref) => throw UnimplementedError('tasteAccountProvider is set in app/'),
);

/// What one account did and nobody took over yet. It stays for as long as the
/// app runs, also away from the area and through a sign-out.
final tasteUnsavedProvider = Provider.family<TasteUnsaved, Object>(
  (ref, account) => TasteUnsaved(),
);

class TasteUnsaved {
  /// Set from the moment the age check said no until the server has it, so
  /// that nobody gets a second try because the network failed. It holds the
  /// newest closed membership and nothing about the date.
  ({String? after})? refusal;

  /// The open introduction last read, so that it can still be reported when the
  /// access can't be read.
  String? introduction;

  final Map<String, Map<String, TasteCardAnswer>> _answers = {};

  /// The newest answer to each card that the phone has not kept yet, by card
  /// ID, the oldest first.
  Map<String, TasteCardAnswer> answersOf(String membershipId) =>
      _answers.putIfAbsent(membershipId, () => {});

  /// After leaving there is nothing to save any more.
  void forgetAnswers(String membershipId) {
    _answers.remove(membershipId)?.clear();
    introduction = null;
  }
}
