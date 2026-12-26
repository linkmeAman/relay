import '../../../core/errors/relay_failure.dart';

/// How a change in the Memes area ended. Controllers return null instead when
/// nobody waits for it any more: the account changed, or nothing was asked.
sealed class TasteResult {
  const TasteResult();
}

final class TasteDone extends TasteResult {
  const TasteDone();
}

final class TasteFailed extends TasteResult {
  const TasteFailed(this.failure);

  final RelayFailure failure;
}

RelayFailure tasteFailure(Object error) =>
    error is RelayFailure ? error : const RelayFailure(RelayErrorCode.internal);

/// Whether [failure] says that the phone shows an old state: a newer change, a
/// membership or introduction that is closed, or an area that is switched off,
/// for which the app has no code of its own.
bool tasteIsOutdated(RelayFailure failure) => switch (failure.code) {
  RelayErrorCode.stale ||
  RelayErrorCode.notFound ||
  RelayErrorCode.unknown => true,
  _ => false,
};
