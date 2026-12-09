/// Named route constants (UIA-031, `design/12` §2). Features navigate by name
/// only (UIA-035).
abstract final class AppRoutes {
  static const String bootName = 'boot';
  static const String welcomeName = 'welcome';
  static const String signUpName = 'signUp';
  static const String signInName = 'signIn';
  static const String verifyEmailName = 'verifyEmail';
  static const String forgotPasswordName = 'forgotPassword';
  static const String resetPasswordName = 'resetPassword';
  static const String restoreName = 'restore';
  static const String updateRequiredName = 'updateRequired';
  static const String chatsName = 'chats';
  static const String newChatName = 'newChat';
  static const String conversationName = 'conversation';
  static const String youName = 'you';
  static const String devicesName = 'devices';
  static const String settingsName = 'settings';
  static const String licensesName = 'licenses';

  static const String boot = '/';
  static const String welcome = '/welcome';
  static const String signUp = '/sign-up';
  static const String signIn = '/sign-in';
  static const String verifyEmail = '/verify-email';
  static const String forgotPassword = '/forgot-password';
  static const String resetPassword = '/reset-password';
  static const String restore = '/restore';
  static const String updateRequired = '/update-required';
  static const String chats = '/chats';
  static const String you = '/you';

  /// Deep-link path used by push taps (UIA-034).
  static const String conversation = '/conversations/:conversationId';

  /// The path parameter of [conversation].
  static const String conversationIdParam = 'conversationId';

  /// The query parameter the email-code auth routes read.
  static const String emailParam = 'email';

  // Nested segments: `/chats/new`, `/you/devices`, `/you/settings` and
  // `/you/settings/licenses`.
  static const String newChatSegment = 'new';
  static const String devicesSegment = 'devices';
  static const String settingsSegment = 'settings';
  static const String licensesSegment = 'licenses';

  /// Full paths of the nested routes, for redirects and tests.
  static const String newChat = '$chats/$newChatSegment';
  static const String devices = '$you/$devicesSegment';
  static const String settings = '$you/$settingsSegment';
  static const String licenses = '$settings/$licensesSegment';

  // Legacy v1 names, removed when the router switches to the table above.
  static const String loginName = 'login';
  static const String registerName = 'register';
  static const String checkEmailName = 'checkEmail';
  static const String homeName = 'home';
  static const String login = '/login';
  static const String register = '/register';
  static const String checkEmail = '/check-email';
  static const String home = '/home';
  static const String newChatLegacy = '/new-chat';
}
