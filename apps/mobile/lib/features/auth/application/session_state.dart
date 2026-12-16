import '../../../core/errors/relay_failure.dart';
import '../../../services/secure_storage/session_store.dart'
    show SessionIdentity;

enum SessionStatus { unknown, signedOut, restoreFailed, signedIn }

/// Immutable session state (UIA-019). It names who is signed in through a
/// credential-free [SessionIdentity]; refresh and access tokens never enter
/// it (UID-044, CE-042, SEC-027).
class SessionState {
  const SessionState({
    required this.status,
    this.identity,
    this.busy = false,
    this.failure,
    this.serverConfigured = false,
    this.credentialsUnsaved = false,
    this.credentialsNotCleared = false,
  });

  final SessionStatus status;

  /// Who is signed in, when [status] is `signedIn`.
  final SessionIdentity? identity;
  final bool busy;
  final RelayFailure? failure;

  /// False when the engine has no usable server, so Welcome must ask for one
  /// before sign-up or sign-in (`ADR-033` §2).
  final bool serverConfigured;

  /// Secure storage refused the newest rotated session. The engine keeps it
  /// in memory and retries, and the stale stored copy is dropped, so the next
  /// start asks to sign in instead of replaying a used token (CE-042,
  /// SEC-027).
  final bool credentialsUnsaved;

  /// Secure storage would not delete a session the engine signed out. The app
  /// is signed out anyway; the server rejects the stale copy on the next
  /// start (CE-043, SEC-027).
  final bool credentialsNotCleared;

  SessionState copyWith({
    SessionStatus? status,
    SessionIdentity? identity,
    bool? busy,
    RelayFailure? failure,
    bool clearFailure = false,
    bool? serverConfigured,
    bool? credentialsUnsaved,
    bool? credentialsNotCleared,
  }) {
    return SessionState(
      status: status ?? this.status,
      identity: identity ?? this.identity,
      busy: busy ?? this.busy,
      failure: clearFailure ? null : (failure ?? this.failure),
      serverConfigured: serverConfigured ?? this.serverConfigured,
      credentialsUnsaved: credentialsUnsaved ?? this.credentialsUnsaved,
      credentialsNotCleared:
          credentialsNotCleared ?? this.credentialsNotCleared,
    );
  }
}
