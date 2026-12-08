/// Immutable account models mapped from the engine in APP3 (UIA-018).
class AccountIdentity {
  const AccountIdentity({
    required this.userId,
    required this.deviceId,
    required this.sessionId,
  });

  final String userId;
  final String deviceId;
  final String sessionId;
}

class RelayDevice {
  const RelayDevice({
    required this.id,
    required this.platform,
    this.name,
    this.createdAt,
    this.lastSeenAt,
    this.current = false,
  });

  final String id;
  final String platform;
  final String? name;
  final DateTime? createdAt;
  final DateTime? lastSeenAt;
  final bool current;

  String get label => (name != null && name!.isNotEmpty) ? name! : platform;
}

class UserLookup {
  const UserLookup({required this.userId, required this.handle});

  final String userId;
  final String handle;
}
