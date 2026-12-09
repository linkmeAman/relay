// ignore: unused_import
import 'package:intl/intl.dart' as intl;

import 'app_localizations.dart';

// ignore_for_file: type=lint

/// The translations for English (`en`).
class AppLocalizationsEn extends AppLocalizations {
  AppLocalizationsEn([String locale = 'en']) : super(locale);

  @override
  String get appTitle => 'Relay';

  @override
  String get signInTitle => 'Sign in';

  @override
  String get createAccountTitle => 'Create account';

  @override
  String get verifyEmailTitle => 'Verify email';

  @override
  String get forgotPasswordTitle => 'Forgot password';

  @override
  String get resetPasswordTitle => 'Reset password';

  @override
  String get fieldServerAddress => 'Server address';

  @override
  String get fieldHandle => 'Handle';

  @override
  String get fieldEmail => 'Email';

  @override
  String get fieldPassword => 'Password';

  @override
  String get fieldConfirmPassword => 'Confirm password';

  @override
  String get fieldVerificationCode => 'Verification code';

  @override
  String get fieldResetCode => 'Reset code';

  @override
  String get fieldNewPassword => 'New password';

  @override
  String get fieldConfirmNewPassword => 'Confirm new password';

  @override
  String get actionSignIn => 'Sign in';

  @override
  String get actionCreateAccount => 'Create account';

  @override
  String get actionVerify => 'Verify';

  @override
  String get actionSendResetEmail => 'Send reset email';

  @override
  String get actionEnterResetToken => 'Enter reset token';

  @override
  String get actionSetNewPassword => 'Set new password';

  @override
  String get actionBackToSignIn => 'Back to sign in';

  @override
  String get actionIAlreadyHaveAccount => 'I already have an account';

  @override
  String get actionRetry => 'Retry';

  @override
  String get actionSignOut => 'Sign out';

  @override
  String get actionRevoke => 'Revoke';

  @override
  String get actionCancel => 'Cancel';

  @override
  String get actionPasteFromClipboard => 'Paste from clipboard';

  @override
  String get actionOpenAdvanced => 'Server';

  @override
  String get validationLoginEmpty =>
      'Enter the server address, your handle and your password.';

  @override
  String get validationRegisterEmpty => 'Fill in handle, email and password.';

  @override
  String get validationPasswordMismatch => 'The two passwords do not match.';

  @override
  String get validationEmailEmpty => 'Enter your email address.';

  @override
  String get validationVerifyTokenEmpty => 'Paste the token from the email.';

  @override
  String get validationResetEmpty => 'Enter the token and a new password.';

  @override
  String get validationHandleInvalid =>
      'Use 3-32 lower-case letters, numbers or underscores.';

  @override
  String get validationEmailInvalid =>
      'Enter an email address like name@example.com.';

  @override
  String get validationPasswordLength => 'Use at least 10 characters.';

  @override
  String get forgotPasswordHint =>
      'We will email a reset token to the address on your account.';

  @override
  String get forgotPasswordSent =>
      'If that email has an account, a reset email is on its way.';

  @override
  String get resetPasswordHint =>
      'Enter the 6-digit code from the reset email, then choose a new password.';

  @override
  String get resetPasswordDone =>
      'Password changed. Sign in with the new password.';

  @override
  String get verifyEmailHint =>
      'Enter the 6-digit code from the verification email.';

  @override
  String get verifyEmailDone => 'Email verified. You can sign in now.';

  @override
  String get registerNextStep => 'Check your email';

  @override
  String registerNextStepBody(String email) {
    return 'We sent a verification token to $email.';
  }

  @override
  String get homeLoading => 'Loading your account';

  @override
  String get homeLabelUser => 'User';

  @override
  String get homeLabelDevice => 'Device';

  @override
  String get homeLabelSession => 'Session';

  @override
  String get homeTechnicalDetails => 'Technical details';

  @override
  String get devicesTitle => 'Devices';

  @override
  String get devicesThisDevice => 'This device';

  @override
  String get devicesEmpty => 'No active devices.';

  @override
  String devicesCount(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count devices',
      one: '1 device',
    );
    return '$_temp0';
  }

  @override
  String get revokeDeviceTitle => 'Revoke device?';

  @override
  String revokeDeviceBody(String name) {
    return '$name will sign out and need to sign in again.';
  }

  @override
  String get signOutTitle => 'Sign out?';

  @override
  String get signOutBody => 'You will need to sign in again on this device.';

  @override
  String get connectionBanner => 'Connecting…';

  @override
  String get errorInvalidCredentials => 'Wrong handle or password.';

  @override
  String get errorEmailNotVerified => 'Verify your email before signing in.';

  @override
  String get errorHandleTaken => 'That handle is already taken.';

  @override
  String get errorInvalidCode =>
      'That code didn\'t work. Check it, or send a new one.';

  @override
  String get errorInvalidToken => 'That token is invalid or has expired.';

  @override
  String get errorDeviceLimit =>
      'This account already has the maximum of 5 devices.';

  @override
  String get errorNotFound => 'No user matches that handle.';

  @override
  String get errorSessionEnded => 'Your session has ended. Sign in again.';

  @override
  String get errorNetwork =>
      'Cannot reach the server. Check the address and your connection.';

  @override
  String errorServerUnreachable(String address) {
    return 'Can\'t reach the server at $address. Check the address and that you\'re on the same Wi-Fi.';
  }

  @override
  String get errorInvalidInput => 'Check the values you entered.';

  @override
  String get errorStorage =>
      'Your local data couldn\'t be opened. Try again, or sign out and back in.';

  @override
  String get errorUnexpected => 'Something went wrong. Try again.';

  @override
  String get errorUpdateRequired =>
      'Update required. This version is no longer supported.';

  @override
  String get a11yShowPassword => 'Show password';

  @override
  String get a11yHidePassword => 'Hide password';

  @override
  String a11yAvatarOf(String handle) {
    return '@$handle';
  }

  @override
  String get messageStatusPending => 'Sending';

  @override
  String get messageStatusSent => 'Sent';

  @override
  String get messageStatusDelivered => 'Delivered';

  @override
  String get messageStatusRead => 'Read';

  @override
  String get messageStatusFailed => 'Not sent';

  @override
  String get chatsTitle => 'Chats';

  @override
  String get settingsTitle => 'Settings';

  @override
  String get actionRefresh => 'Refresh devices';

  @override
  String get checkEmailTitle => 'Check your email';

  @override
  String checkEmailBody(String email) {
    return 'We sent a verification token to $email. Paste it on the next screen to finish.';
  }

  @override
  String get actionContinue => 'Continue';

  @override
  String get chatsEmptyBody =>
      'Start a chat with a friend\'s username. Your messages reach them even when they\'re offline.';

  @override
  String get newChatTitle => 'New chat';

  @override
  String get actionStartChat => 'Start a chat';

  @override
  String get actionNewChat => 'New chat';

  @override
  String get composerHint => 'Message';

  @override
  String get actionSend => 'Send';

  @override
  String get chatUnavailable => 'Chat is coming soon';

  @override
  String get chatUnavailableBody =>
      'Messages will appear here once the engine is connected.';

  @override
  String get validationRequired => 'This is required.';

  @override
  String get fieldServerAddressHint =>
      'Only change this if you run your own Relay server.';

  @override
  String get appTagline => 'Private one-to-one messaging.';

  @override
  String get devicesPlatformIos => 'iPhone';

  @override
  String get devicesPlatformAndroid => 'Android';

  @override
  String get brandWordmark => 'relay';

  @override
  String get a11yClear => 'Clear';

  @override
  String a11yCodeProgress(int entered, int length) {
    return '$entered of $length digits entered';
  }

  @override
  String a11yStepProgress(int step, int count) {
    return 'Step $step of $count';
  }

  @override
  String uiPreviewSelf(String preview) {
    return 'You: $preview';
  }

  @override
  String get uiMessageRemoved => 'Message removed';

  @override
  String get uiNotSent => 'Not sent';

  @override
  String get uiToday => 'Today';

  @override
  String get uiYesterday => 'Yesterday';

  @override
  String get chatsLoading => 'Loading your chats';

  @override
  String get chatsEmptyTitle => 'No chats yet';

  @override
  String chatsEmptyTitleNamed(String handle) {
    return 'Welcome, @$handle!';
  }

  @override
  String get chatRowNoMessages => 'No messages yet';

  @override
  String chatRowSemantics(
    String handle,
    int unread,
    String time,
    String preview,
  ) {
    String _temp0 = intl.Intl.pluralLogic(
      unread,
      locale: localeName,
      other: '$unread unread messages, ',
      one: '1 unread message, ',
      zero: '',
    );
    return '$handle, $_temp0$time, $preview';
  }

  @override
  String get actionCopyUsername => 'Copy username';

  @override
  String get usernameCopied => 'Username copied.';

  @override
  String get connectionUpdating => 'Updating…';

  @override
  String get connectionOffline => 'Waiting for network…';

  @override
  String get newChatSearchHint => 'friend_username';

  @override
  String get newChatHelp =>
      'Relay finds people by their exact username. Ask your friend for theirs.';

  @override
  String newChatSearching(String handle) {
    return 'Looking for @$handle…';
  }

  @override
  String get newChatTapToStart => 'Tap to start chatting';

  @override
  String get newChatSelfTitle => 'That\'s you!';

  @override
  String get newChatSelfBody => 'Try a friend\'s username instead.';

  @override
  String newChatNotFoundTitle(String handle) {
    return 'No one\'s using @$handle';
  }

  @override
  String get newChatNotFoundBody =>
      'Check the spelling, or ask your friend to sign up first.';

  @override
  String get conversationFallbackTitle => 'Chat';

  @override
  String get conversationLoading => 'Loading messages';

  @override
  String conversationEmptyTitle(String handle) {
    return 'Say hi to @$handle';
  }

  @override
  String get conversationEmptyBody =>
      'Messages are delivered even if they\'re offline right now.';

  @override
  String get conversationNewMessages => 'New messages';

  @override
  String get actionJumpToLatest => 'Jump to latest';

  @override
  String jumpToLatestBadge(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count new messages',
      one: '1 new message',
    );
    return '$_temp0';
  }

  @override
  String get messageOptionsTitle => 'Message';

  @override
  String get actionCopyText => 'Copy text';

  @override
  String get textCopied => 'Copied.';

  @override
  String get actionTryAgain => 'Try again';

  @override
  String get actionDeleteMessage => 'Delete';

  @override
  String get deleteFailedTitle => 'Delete this message?';

  @override
  String get deleteFailedBody => 'It was never sent, so only you can see it.';

  @override
  String get messageFailedOptions => 'Not sent · Tap for options';

  @override
  String get messageSenderYou => 'You';

  @override
  String composerBytesLeft(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count bytes left',
      one: '1 byte left',
    );
    return '$_temp0';
  }

  @override
  String get composerTooLong => 'That message is too long.';

  @override
  String get bootLoading => 'Getting things ready…';

  @override
  String get devicesLoading => 'Loading your devices';

  @override
  String get youTitle => 'You';

  @override
  String get youDevicesSubtitle => 'Where you\'re signed in';

  @override
  String get youSettingsSubtitle => 'Server, about, licenses';

  @override
  String get licensesTitle => 'Open-source licenses';

  @override
  String get welcomeTitle => 'Pass it on.';

  @override
  String get welcomeBody => 'Private one-to-one chats that always get there.';

  @override
  String get updateRequiredBody =>
      'This version of Relay can\'t talk to the server any more. Install the latest version to keep chatting.';

  @override
  String get settingsServerLocked => 'Sign out to change the server.';

  @override
  String get settingsServerUnknown => 'No server set';
}
