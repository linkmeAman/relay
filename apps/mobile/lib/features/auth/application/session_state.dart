import '../../../core/errors/relay_failure.dart';
import '../../../services/secure_storage/session_store.dart';

enum SessionStatus { unknown, signedOut, restoreFailed, signedIn }

/// Immutable session state (UIA-019). The refresh token is only carried in
/// [session] for secure-storage persistence; it is never rendered.
class SessionState {
  const SessionState({
    required this.status,
    this.session,
    this.busy = false,
    this.failure,
  });

  final SessionStatus status;
  final StoredSession? session;
  final bool busy;
  final RelayFailure? failure;

  SessionState copyWith({
    SessionStatus? status,
    StoredSession? session,
    bool? busy,
    RelayFailure? failure,
    bool clearFailure = false,
  }) {
    return SessionState(
      status: status ?? this.status,
      session: session ?? this.session,
      busy: busy ?? this.busy,
      failure: clearFailure ? null : (failure ?? this.failure),
    );
  }
}
