/// Why a server address can't be saved (`design/13` §3).
enum ServerUrlError {
  /// Not an absolute `http`/`https` origin with a host, or it carries a
  /// path, query, fragment or user info.
  format,

  /// A release build accepts `https` only (`ADR-033` §2).
  httpsRequired,
}

/// The outcome of [validateServerUrl]: the normalized [url] when valid,
/// otherwise the [error].
typedef ServerUrlCheck = ({String? url, ServerUrlError? error});

/// Validates a typed server address (`design/13` §3). It trims whitespace and
/// trailing slashes, then requires an absolute `http`/`https` origin with a
/// host and no path other than `/`, no query and no fragment. With
/// [releaseMode] (the app passes `kReleaseMode`) only `https` is allowed.
ServerUrlCheck validateServerUrl(String raw, {required bool releaseMode}) {
  var value = raw.trim();
  while (value.endsWith('/')) {
    value = value.substring(0, value.length - 1);
  }
  final uri = Uri.tryParse(value);
  if (value.isEmpty ||
      uri == null ||
      !(uri.isScheme('http') || uri.isScheme('https')) ||
      uri.host.isEmpty ||
      uri.userInfo.isNotEmpty ||
      uri.path.isNotEmpty ||
      uri.hasQuery ||
      (uri.hasPort && (uri.port < 1 || uri.port > 65535)) ||
      uri.hasFragment) {
    return (url: null, error: ServerUrlError.format);
  }
  if (releaseMode && !uri.isScheme('https')) {
    return (url: null, error: ServerUrlError.httpsRequired);
  }
  return (url: uri.toString(), error: null);
}

/// Whether [url] is a server the app may use in this build mode.
bool isUsableServerUrl(String? url, {required bool releaseMode}) =>
    url != null && validateServerUrl(url, releaseMode: releaseMode).url != null;

/// The `host:port` the server chip shows (`design/13` §2); the port only when
/// it is explicit.
String serverHostLabel(String url) {
  final uri = Uri.tryParse(url.trim());
  if (uri == null || uri.host.isEmpty) return url.trim();
  final host = uri.host.contains(':') ? '[${uri.host}]' : uri.host;
  return uri.hasPort ? '$host:${uri.port}' : host;
}
