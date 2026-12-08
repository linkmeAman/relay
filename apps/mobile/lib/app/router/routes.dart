/// Named route constants (UIA-031). Features navigate by name only (UIA-035).
abstract final class AppRoutes {
  static const String loginName = 'login';
  static const String registerName = 'register';
  static const String checkEmailName = 'checkEmail';
  static const String verifyEmailName = 'verifyEmail';
  static const String forgotPasswordName = 'forgotPassword';
  static const String resetPasswordName = 'resetPassword';
  static const String restoreName = 'restore';
  static const String homeName = 'home';
  static const String newChatName = 'newChat';
  static const String conversationName = 'conversation';

  static const String login = '/login';
  static const String register = '/register';
  static const String checkEmail = '/check-email';
  static const String verifyEmail = '/verify-email';
  static const String forgotPassword = '/forgot-password';
  static const String resetPassword = '/reset-password';
  static const String restore = '/restore';
  static const String home = '/home';
  static const String newChat = '/new-chat';

  /// Deep-link path used by push taps (UIA-034).
  static const String conversation = '/conversations/:conversationId';
}
