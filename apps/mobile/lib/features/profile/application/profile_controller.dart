import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/errors/relay_failure.dart';
import '../data/profile_models.dart';
import '../data/profile_repository.dart';
import 'profile_state.dart';

final profileControllerProvider =
    NotifierProvider.autoDispose<ProfileController, ProfileState>(
      ProfileController.new,
    );

/// Loads the signed-in account for the You hub (`design/15` §1): first the
/// details saved on this device, then the server's.
///
/// The repository belongs to one account, so another account rebuilds this
/// notifier: it starts from [ProfileLoading], and answers still on their way
/// for the old account are dropped.
class ProfileController extends Notifier<ProfileState> {
  @override
  ProfileState build() {
    unawaited(_load(ref, ref.watch(profileRepositoryProvider)));
    return const ProfileLoading();
  }

  /// Asks the server again after a failure. Saved details and the failure stay
  /// visible until the answer arrives.
  void retry() {
    final repository = ref.read(profileRepositoryProvider);
    switch (state) {
      case ProfileRefreshFailed(:final me, :final failure):
        state = ProfileRefreshing(me, lastFailure: failure);
        unawaited(_refresh(ref, repository, saved: me));
      case ProfileUnavailable():
        state = const ProfileLoading();
        unawaited(_load(ref, repository));
      case ProfileLoading() || ProfileRefreshing() || ProfileFresh():
        break;
    }
  }

  /// [asked] is the ref of the build that asked. Riverpod unmounts it when the
  /// account changes, unlike [ref], which then already belongs to the new one.
  Future<void> _load(Ref asked, ProfileRepository repository) async {
    Me? saved;
    try {
      saved = await repository.cachedMe();
    } on Object {
      // Unreadable details count as nothing saved; the server is still asked.
    }
    if (!asked.mounted) return;
    if (saved != null) state = ProfileRefreshing(saved);
    await _refresh(asked, repository, saved: saved);
  }

  Future<void> _refresh(
    Ref asked,
    ProfileRepository repository, {
    required Me? saved,
  }) async {
    ProfileState next;
    try {
      next = ProfileFresh(await repository.me());
    } on Object catch (error) {
      final failure = error is RelayFailure
          ? error
          : const RelayFailure(RelayErrorCode.internal);
      next = saved == null || _sessionEnded(failure.code)
          ? ProfileUnavailable(failure)
          : ProfileRefreshFailed(saved, failure);
    }
    if (asked.mounted) state = next;
  }

  /// Whether the failure says that nobody is signed in any more; saved
  /// details are not shown then.
  static bool _sessionEnded(RelayErrorCode code) => switch (code) {
    RelayErrorCode.unauthorized ||
    RelayErrorCode.tokenReused ||
    RelayErrorCode.notSignedIn => true,
    _ => false,
  };
}
