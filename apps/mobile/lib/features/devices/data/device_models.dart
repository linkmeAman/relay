/// A device signed in to the account, mapped from the engine (UIA-018).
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
