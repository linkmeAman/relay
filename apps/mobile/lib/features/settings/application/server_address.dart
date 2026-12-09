/// The saved server URL as Settings shows it: host and port only, e.g.
/// `192.168.1.46:8080` (`design/15` §3). The port appears only when the URL
/// names one. Returns null when there is no usable address, and the URL as
/// given when it has no host.
String? serverAddressLabel(String? url) {
  final trimmed = url?.trim() ?? '';
  if (trimmed.isEmpty) return null;
  final uri = Uri.tryParse(trimmed);
  if (uri == null || uri.host.isEmpty) return trimmed;
  final host = uri.host.contains(':') ? '[${uri.host}]' : uri.host;
  return uri.hasPort ? '$host:${uri.port}' : host;
}
