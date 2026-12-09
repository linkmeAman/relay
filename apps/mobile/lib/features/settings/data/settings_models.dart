/// This device's ids from `account_whoami`, shown under Technical details
/// (`design/15` §3). Ids are not secrets; tokens are never part of it.
class TechnicalDetails {
  const TechnicalDetails({
    required this.userId,
    required this.deviceId,
    required this.sessionId,
  });

  final String userId;
  final String deviceId;
  final String sessionId;
}
