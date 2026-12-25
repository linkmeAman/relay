import '../../../core/errors/relay_failure.dart';
import '../data/profile_models.dart';

/// What the You header knows about the signed-in account (`design/15` §1,
/// UIA-019). The account always exists, so there is no empty state.
sealed class ProfileState {
  const ProfileState();
}

/// Neither saved nor fresh details are known yet.
class ProfileLoading extends ProfileState {
  const ProfileLoading();
}

/// The details saved on this device, while the server is asked for newer ones.
class ProfileRefreshing extends ProfileState {
  const ProfileRefreshing(this.me, {this.lastFailure});

  final Me me;

  /// Why the previous attempt failed, during a retry; its note stays on screen
  /// until the answer arrives.
  final RelayFailure? lastFailure;
}

/// The details saved on this device, after the server could not be asked.
class ProfileRefreshFailed extends ProfileState {
  const ProfileRefreshFailed(this.me, this.failure);

  final Me me;
  final RelayFailure failure;
}

/// The details as the server just returned them.
class ProfileFresh extends ProfileState {
  const ProfileFresh(this.me);

  final Me me;
}

/// Nothing to show: no details are saved, or the session ended.
class ProfileUnavailable extends ProfileState {
  const ProfileUnavailable(this.failure);

  final RelayFailure failure;
}
