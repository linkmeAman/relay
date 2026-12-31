import '../../features/taste/presentation/taste_routes.dart';
import '../../features/reminders/presentation/reminders_routes.dart';
import '../../features/settings/presentation/look_routes.dart';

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
  static const String chatInfoName = 'chatInfo';
  static const String savedMessagesName = 'savedMessages';
  static const String reportSentName = 'reportSent';
  static const String youName = 'you';
  static const String devicesName = 'devices';
  static const String settingsName = 'settings';
  static const String blockedPeopleName = 'blockedPeople';
  static const String deleteAccountName = 'deleteAccount';
  static const String licensesName = 'licenses';
  static const String lookName = LookRoutes.name;
  static const String remindersName = RemindersRoutes.name;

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
  static const String reminders = RemindersRoutes.path;

  /// Deep-link path used by push taps (UIA-034).
  static const String conversation = '/conversations/:conversationId';

  /// The path parameter of [conversation].
  static const String conversationIdParam = 'conversationId';
  static const String messageIdParam = 'messageId';
  static const String savedMessages = '/saved-messages';

  /// The query parameter the email-code auth routes read.
  static const String emailParam = 'email';

  /// Sign in's query parameters: the handle to prefill, and `1` after an
  /// email was verified (`design/13` §5).
  static const String handleParam = 'handle';
  static const String verifiedParam = 'verified';

  // Nested segments: `/chats/new`, `/conversations/:conversationId/info`,
  // `/conversations/:conversationId/reported`,
  // `/you/devices`, `/you/settings` and `/you/settings/licenses`.
  static const String newChatSegment = 'new';
  static const String chatInfoSegment = 'info';
  static const String reportSentSegment = 'reported';
  static const String devicesSegment = 'devices';
  static const String settingsSegment = 'settings';
  static const String blockedPeopleSegment = 'blocked';
  static const String deleteAccountSegment = 'delete-account';
  static const String licensesSegment = 'licenses';
  static const String lookSegment = LookRoutes.segment;

  /// Full paths of the nested routes, for redirects and tests.
  static const String newChat = '$chats/$newChatSegment';
  static const String devices = '$you/$devicesSegment';
  static const String settings = '$you/$settingsSegment';
  static const String blockedPeople = '$settings/$blockedPeopleSegment';
  static const String deleteAccount = '$settings/$deleteAccountSegment';
  static const String licenses = '$settings/$licensesSegment';
  static const String look = '$settings/$lookSegment';

  /// Memes, only when `RELAY_TASTE` is on. The feature names its own routes in
  /// `TasteRoutes`.
  static const String taste = TasteRoutes.hub;
}
