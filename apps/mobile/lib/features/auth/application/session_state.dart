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
    this.accountDeleted = false,
    this.interactive = false,
  });

  final SessionStatus status;

  /// Who is signed in, when [status] is `signedIn`.
  final SessionIdentity? identity;
  final bool busy;
  final RelayFailure? failure;
  final bool accountDeleted;

  /// This session was established by an interactive sign-in or sign-up.
  final bool interactive;

  /// False when the engine has no usable server, so Welcome must ask for one
  /// before sign-up or sign-in (`ADR-033` §2).
  final bool serverConfigured;

  /// Secure storage refused the newest rotated session. The engine keeps it
  /// in memory and retries, and attempts to drop the stale stored copy so
  /// the next start asks to sign in instead of replaying a used token
  /// (CE-042, SEC-027).
  final bool credentialsUnsaved;

  /// Secure storage failed to delete a stale or signed-out session. Local
  /// state is signed out after logout, but may remain signed in after rotation
  /// cleanup. The credential may still remain on this device; remote rejection
  /// on the next start is not guaranteed if revocation did not reach the server
  /// (CE-043, SEC-027).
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
    bool? accountDeleted,
    bool? interactive,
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
      accountDeleted: accountDeleted ?? this.accountDeleted,
      interactive: interactive ?? this.interactive,
    );
  }
}
