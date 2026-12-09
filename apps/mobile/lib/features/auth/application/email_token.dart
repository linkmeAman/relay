/// Extracts the token carried by a verification or reset email.
///
/// The email shows a link (`<base>/verify-email?token=…`) that cannot open the
/// app yet, so the screens accept either the bare code or the whole link.
/// Returns the `token` query parameter when the trimmed [input] parses as a URI
/// that carries one, else the trimmed input itself.
String extractEmailToken(String input) {
  final trimmed = input.trim();
  final uri = Uri.tryParse(trimmed);
  if (uri == null) return trimmed;
  final token = uri.queryParameters['token'];
  if (token == null || token.isEmpty) return trimmed;
  return token;
}
