/// Masks an email for display on the code screens (`design/13` §4.4): the
/// first character of the local part, `•••`, then `@domain`, so
/// `alice@gmail.com` becomes `a•••@gmail.com`. The full address is never
/// shown back once it has been sent.
String maskEmail(String email) {
  final value = email.trim();
  final at = value.lastIndexOf('@');
  if (at < 0) return _mask;
  final local = value.substring(0, at);
  final domain = value.substring(at + 1);
  final first = local.isEmpty ? '' : String.fromCharCode(local.runes.first);
  return '$first$_mask@$domain';
}

const String _mask = '•••';
