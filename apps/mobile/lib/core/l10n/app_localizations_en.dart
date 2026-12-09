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
  String get fieldMessage => 'Message';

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
  String revokeDeviceTitle(String name) {
    return 'Sign out $name?';
  }

  @override
  String get revokeDeviceBody =>
      'That device will be signed out right away and will need the password to sign back in.';

  @override
  String get signOutTitle => 'Sign out of this device?';

  @override
  String get signOutBody =>
      'You\'ll need your username and password to sign back in. Your chats stay on the server.';

  @override
  String get lookupNotFound => 'No user matches that handle.';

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
  String get messageTapToRetry => 'Tap to retry';

  @override
  String get messageRemoved => 'This message was removed';

  @override
  String get chatComingSoon => 'Chat is coming soon';

  @override
  String get chatComingSoonBody =>
      'Messages arrive here once the engine is connected.';

  @override
  String get chatsTitle => 'Chats';

  @override
  String get settingsTitle => 'Settings';

  @override
  String get checkEmailTitle => 'Check your email';

  @override
  String checkEmailBody(String email) {
    return 'We sent a verification token to $email. Paste it on the next screen to finish.';
  }

  @override
  String get actionContinue => 'Continue';

  @override
  String get chatsEmpty => 'No chats yet';

  @override
  String get chatsEmptyBody => 'Start a conversation with someone\'s handle.';

  @override
  String get newChatTitle => 'New chat';

  @override
  String get newChatHint =>
      'Enter the handle of the person you want to talk to.';

  @override
  String get newChatSelf => 'That is your own handle.';

  @override
  String get actionStartChat => 'Start chat';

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
  String unreadMessages(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count unread messages',
      one: '1 unread message',
    );
    return '$_temp0';
  }

  @override
  String get appTagline => 'Private one-to-one messaging.';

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

  @override
  String devicesBody(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'You\'re signed in on $count devices.',
      one: 'You\'re signed in on 1 device.',
    );
    return '$_temp0 Relay allows up to 5.';
  }

  @override
  String get devicesThisSection => 'This device';

  @override
  String get devicesActiveNow => 'Active now';

  @override
  String get devicesOtherSection => 'Other devices';

  @override
  String devicesLastSeen(String relative) {
    return 'Last active $relative';
  }

  @override
  String get devicesOnlyThis =>
      'No other devices. Sign in on another phone and it\'ll show up here.';

  @override
  String devicesRevoked(String name) {
    return '$name signed out.';
  }

  @override
  String get settingsServerSection => 'Server';

  @override
  String get settingsAboutSection => 'About';

  @override
  String settingsVersion(String version) {
    return 'Version $version';
  }
}
