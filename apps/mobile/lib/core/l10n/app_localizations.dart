import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:material_ui/material_ui.dart' show GlobalMaterialLocalizations;
import 'package:intl/intl.dart' as intl;

import 'app_localizations_en.dart';

// ignore_for_file: type=lint

/// Callers can lookup localized strings with an instance of AppLocalizations
/// returned by `AppLocalizations.of(context)`.
///
/// Applications need to include `AppLocalizations.delegate()` in their app's
/// `localizationDelegates` list, and the locales they support in the app's
/// `supportedLocales` list. For example:
///
/// ```dart
/// import 'l10n/app_localizations.dart';
///
/// return MaterialApp(
///   localizationsDelegates: AppLocalizations.localizationsDelegates,
///   supportedLocales: AppLocalizations.supportedLocales,
///   home: MyApplicationHome(),
/// );
/// ```
///
/// ## Update pubspec.yaml
///
/// Please make sure to update your pubspec.yaml to include the following
/// packages:
///
/// ```yaml
/// dependencies:
///   # Internationalization support.
///   flutter_localizations:
///     sdk: flutter
///   intl: any # Use the pinned version from flutter_localizations
///
///   # Rest of dependencies
/// ```
///
/// ## iOS Applications
///
/// iOS applications define key application metadata, including supported
/// locales, in an Info.plist file that is built into the application bundle.
/// To configure the locales supported by your app, you’ll need to edit this
/// file.
///
/// First, open your project’s ios/Runner.xcworkspace Xcode workspace file.
/// Then, in the Project Navigator, open the Info.plist file under the Runner
/// project’s Runner folder.
///
/// Next, select the Information Property List item, select Add Item from the
/// Editor menu, then select Localizations from the pop-up menu.
///
/// Select and expand the newly-created Localizations item then, for each
/// locale your application supports, add a new item and select the locale
/// you wish to add from the pop-up menu in the Value field. This list should
/// be consistent with the languages listed in the AppLocalizations.supportedLocales
/// property.
abstract class AppLocalizations {
  AppLocalizations(String locale)
    : localeName = intl.Intl.canonicalizedLocale(locale.toString());

  final String localeName;

  static AppLocalizations of(BuildContext context) {
    return Localizations.of<AppLocalizations>(context, AppLocalizations)!;
  }

  static const LocalizationsDelegate<AppLocalizations> delegate =
      _AppLocalizationsDelegate();

  /// A list of this localizations delegate along with the default localizations
  /// delegates.
  ///
  /// Returns a list of localizations delegates containing this delegate along with
  /// GlobalMaterialLocalizations.delegates.
  ///
  /// Additional delegates can be added by appending to this list in
  /// MaterialApp. This list does not have to be used at all if a custom list
  /// of delegates is preferred or required.
  static const List<LocalizationsDelegate<dynamic>> localizationsDelegates =
      <LocalizationsDelegate<dynamic>>[
        delegate,
        ...GlobalMaterialLocalizations.delegates,
      ];

  /// A list of this localizations delegate's supported locales.
  static const List<Locale> supportedLocales = <Locale>[Locale('en')];

  /// Product name shown in the app bar and as the window title.
  ///
  /// In en, this message translates to:
  /// **'Relay'**
  String get appTitle;

  /// Title of the sign-in screen.
  ///
  /// In en, this message translates to:
  /// **'Sign in'**
  String get signInTitle;

  /// Title of the account creation screen.
  ///
  /// In en, this message translates to:
  /// **'Create account'**
  String get createAccountTitle;

  /// Title of the email verification screen.
  ///
  /// In en, this message translates to:
  /// **'Verify email'**
  String get verifyEmailTitle;

  /// Title of the forgot password screen.
  ///
  /// In en, this message translates to:
  /// **'Forgot password'**
  String get forgotPasswordTitle;

  /// Title of the reset password screen.
  ///
  /// In en, this message translates to:
  /// **'Reset password'**
  String get resetPasswordTitle;

  /// Label of the server address field under Advanced.
  ///
  /// In en, this message translates to:
  /// **'Server address'**
  String get fieldServerAddress;

  /// Label of the handle field.
  ///
  /// In en, this message translates to:
  /// **'Handle'**
  String get fieldHandle;

  /// Label of the email field.
  ///
  /// In en, this message translates to:
  /// **'Email'**
  String get fieldEmail;

  /// Label of the password field.
  ///
  /// In en, this message translates to:
  /// **'Password'**
  String get fieldPassword;

  /// Label of the password confirmation field.
  ///
  /// In en, this message translates to:
  /// **'Confirm password'**
  String get fieldConfirmPassword;

  /// Label of the six-digit email verification code field.
  ///
  /// In en, this message translates to:
  /// **'Verification code'**
  String get fieldVerificationCode;

  /// Label of the six-digit password reset code field.
  ///
  /// In en, this message translates to:
  /// **'Reset code'**
  String get fieldResetCode;

  /// Label of the new password field on the reset screen.
  ///
  /// In en, this message translates to:
  /// **'New password'**
  String get fieldNewPassword;

  /// Label of the new password confirmation field.
  ///
  /// In en, this message translates to:
  /// **'Confirm new password'**
  String get fieldConfirmNewPassword;

  /// Label of the message composer field.
  ///
  /// In en, this message translates to:
  /// **'Message'**
  String get fieldMessage;

  /// Button that signs in with handle and password.
  ///
  /// In en, this message translates to:
  /// **'Sign in'**
  String get actionSignIn;

  /// Button that creates a new account.
  ///
  /// In en, this message translates to:
  /// **'Create account'**
  String get actionCreateAccount;

  /// Button that submits the email verification token.
  ///
  /// In en, this message translates to:
  /// **'Verify'**
  String get actionVerify;

  /// Button that requests a password reset email.
  ///
  /// In en, this message translates to:
  /// **'Send reset email'**
  String get actionSendResetEmail;

  /// Button that opens the reset token screen.
  ///
  /// In en, this message translates to:
  /// **'Enter reset token'**
  String get actionEnterResetToken;

  /// Button that sets the new password.
  ///
  /// In en, this message translates to:
  /// **'Set new password'**
  String get actionSetNewPassword;

  /// Button that returns to the sign-in screen.
  ///
  /// In en, this message translates to:
  /// **'Back to sign in'**
  String get actionBackToSignIn;

  /// Link from account creation back to sign in.
  ///
  /// In en, this message translates to:
  /// **'I already have an account'**
  String get actionIAlreadyHaveAccount;

  /// Button that repeats a failed, retryable request.
  ///
  /// In en, this message translates to:
  /// **'Retry'**
  String get actionRetry;

  /// Button and tooltip that signs out of this device.
  ///
  /// In en, this message translates to:
  /// **'Sign out'**
  String get actionSignOut;

  /// Button that dismisses a confirmation dialog.
  ///
  /// In en, this message translates to:
  /// **'Cancel'**
  String get actionCancel;

  /// Button that fills the token field from the clipboard.
  ///
  /// In en, this message translates to:
  /// **'Paste from clipboard'**
  String get actionPasteFromClipboard;

  /// Expander title that reveals the developer server address setting.
  ///
  /// In en, this message translates to:
  /// **'Server'**
  String get actionOpenAdvanced;

  /// Inline error when the sign-in form is submitted empty.
  ///
  /// In en, this message translates to:
  /// **'Enter the server address, your handle and your password.'**
  String get validationLoginEmpty;

  /// Inline error when the account form is submitted empty.
  ///
  /// In en, this message translates to:
  /// **'Fill in handle, email and password.'**
  String get validationRegisterEmpty;

  /// Inline error when the password confirmation differs.
  ///
  /// In en, this message translates to:
  /// **'The two passwords do not match.'**
  String get validationPasswordMismatch;

  /// Inline error when the reset email form is submitted empty.
  ///
  /// In en, this message translates to:
  /// **'Enter your email address.'**
  String get validationEmailEmpty;

  /// Inline error when the verification token is missing.
  ///
  /// In en, this message translates to:
  /// **'Paste the token from the email.'**
  String get validationVerifyTokenEmpty;

  /// Inline error when the reset form is submitted empty.
  ///
  /// In en, this message translates to:
  /// **'Enter the token and a new password.'**
  String get validationResetEmpty;

  /// Inline error when the handle does not match the server rule.
  ///
  /// In en, this message translates to:
  /// **'Use 3-32 lower-case letters, numbers or underscores.'**
  String get validationHandleInvalid;

  /// Inline error when the email is not syntactically valid.
  ///
  /// In en, this message translates to:
  /// **'Enter an email address like name@example.com.'**
  String get validationEmailInvalid;

  /// Inline error when the password is shorter than the server allows.
  ///
  /// In en, this message translates to:
  /// **'Use at least 10 characters.'**
  String get validationPasswordLength;

  /// Explanation on the forgot password screen.
  ///
  /// In en, this message translates to:
  /// **'We will email a reset token to the address on your account.'**
  String get forgotPasswordHint;

  /// Confirmation shown once a reset email has been requested.
  ///
  /// In en, this message translates to:
  /// **'If that email has an account, a reset email is on its way.'**
  String get forgotPasswordSent;

  /// Explanation on the reset password screen.
  ///
  /// In en, this message translates to:
  /// **'Enter the 6-digit code from the reset email, then choose a new password.'**
  String get resetPasswordHint;

  /// Confirmation shown once the password has been changed.
  ///
  /// In en, this message translates to:
  /// **'Password changed. Sign in with the new password.'**
  String get resetPasswordDone;

  /// Explanation on the email verification screen.
  ///
  /// In en, this message translates to:
  /// **'Enter the 6-digit code from the verification email.'**
  String get verifyEmailHint;

  /// Confirmation shown once the email is verified.
  ///
  /// In en, this message translates to:
  /// **'Email verified. You can sign in now.'**
  String get verifyEmailDone;

  /// Title of the screen shown after creating an account.
  ///
  /// In en, this message translates to:
  /// **'Check your email'**
  String get registerNextStep;

  /// Explains where the verification token was sent.
  ///
  /// In en, this message translates to:
  /// **'We sent a verification token to {email}.'**
  String registerNextStepBody(String email);

  /// Loading label of the You header and of Technical details in Settings (design/15 §1, §3).
  ///
  /// In en, this message translates to:
  /// **'Loading your account'**
  String get homeLoading;

  /// Label of the user id row.
  ///
  /// In en, this message translates to:
  /// **'User'**
  String get homeLabelUser;

  /// Label of the device id row.
  ///
  /// In en, this message translates to:
  /// **'Device'**
  String get homeLabelDevice;

  /// Label of the session id row.
  ///
  /// In en, this message translates to:
  /// **'Session'**
  String get homeLabelSession;

  /// Expandable Settings row that reveals the user, device and session ids (design/15 §3).
  ///
  /// In en, this message translates to:
  /// **'Technical details'**
  String get homeTechnicalDetails;

  /// Title of the Devices screen and of its row on You (design/15 §1, §2).
  ///
  /// In en, this message translates to:
  /// **'Devices'**
  String get devicesTitle;

  /// Title of the confirmation before signing another device out (design/15 §2, UID-025).
  ///
  /// In en, this message translates to:
  /// **'Sign out {name}?'**
  String revokeDeviceTitle(String name);

  /// Body of the confirmation before signing another device out (design/15 §2, UID-025).
  ///
  /// In en, this message translates to:
  /// **'That device will be signed out right away and will need the password to sign back in.'**
  String get revokeDeviceBody;

  /// Title of the sign-out confirmation on You (design/15 §1).
  ///
  /// In en, this message translates to:
  /// **'Sign out of this device?'**
  String get signOutTitle;

  /// Body of the sign-out confirmation on You (design/15 §1).
  ///
  /// In en, this message translates to:
  /// **'You\'ll need your username and password to sign back in. Your chats stay on the server.'**
  String get signOutBody;

  /// Empty state when no user has the looked-up handle.
  ///
  /// In en, this message translates to:
  /// **'No user matches that handle.'**
  String get lookupNotFound;

  /// Banner shown once the connection has been offline for two seconds.
  ///
  /// In en, this message translates to:
  /// **'Connecting…'**
  String get connectionBanner;

  /// The server rejected the handle and password.
  ///
  /// In en, this message translates to:
  /// **'Wrong handle or password.'**
  String get errorInvalidCredentials;

  /// The account exists but its email is not verified.
  ///
  /// In en, this message translates to:
  /// **'Verify your email before signing in.'**
  String get errorEmailNotVerified;

  /// Another account already uses this handle.
  ///
  /// In en, this message translates to:
  /// **'That handle is already taken.'**
  String get errorHandleTaken;

  /// Banner shown when the six-digit email code is wrong, expired or used up (ADR-031).
  ///
  /// In en, this message translates to:
  /// **'That code didn\'t work. Check it, or send a new one.'**
  String get errorInvalidCode;

  /// A verification or reset token was rejected.
  ///
  /// In en, this message translates to:
  /// **'That token is invalid or has expired.'**
  String get errorInvalidToken;

  /// Signing in would exceed the per-account device limit.
  ///
  /// In en, this message translates to:
  /// **'This account already has the maximum of 5 devices.'**
  String get errorDeviceLimit;

  /// A lookup or conversation target does not exist.
  ///
  /// In en, this message translates to:
  /// **'No user matches that handle.'**
  String get errorNotFound;

  /// The session was revoked or the token no longer works.
  ///
  /// In en, this message translates to:
  /// **'Your session has ended. Sign in again.'**
  String get errorSessionEnded;

  /// The server could not be reached.
  ///
  /// In en, this message translates to:
  /// **'Cannot reach the server. Check the address and your connection.'**
  String get errorNetwork;

  /// The transport failed; names the server address the app tried.
  ///
  /// In en, this message translates to:
  /// **'Can\'t reach the server at {address}. Check the address and that you\'re on the same Wi-Fi.'**
  String errorServerUnreachable(String address);

  /// The server rejected the submitted values.
  ///
  /// In en, this message translates to:
  /// **'Check the values you entered.'**
  String get errorInvalidInput;

  /// Shown when the on-device chat database can't be opened or upgraded (ADR-032 §5).
  ///
  /// In en, this message translates to:
  /// **'Your local data couldn\'t be opened. Try again, or sign out and back in.'**
  String get errorStorage;

  /// Fallback for an internal or unknown error.
  ///
  /// In en, this message translates to:
  /// **'Something went wrong. Try again.'**
  String get errorUnexpected;

  /// Blocking notice when the client protocol version is unsupported.
  ///
  /// In en, this message translates to:
  /// **'Update required. This version is no longer supported.'**
  String get errorUpdateRequired;

  /// Tooltip of the password reveal toggle while the password is hidden.
  ///
  /// In en, this message translates to:
  /// **'Show password'**
  String get a11yShowPassword;

  /// Tooltip of the password reveal toggle while the password is shown.
  ///
  /// In en, this message translates to:
  /// **'Hide password'**
  String get a11yHidePassword;

  /// Screen-reader label of an avatar: the username with its @ (design/11 §5).
  ///
  /// In en, this message translates to:
  /// **'@{handle}'**
  String a11yAvatarOf(String handle);

  /// Screen-reader status of a message the server has not accepted yet.
  ///
  /// In en, this message translates to:
  /// **'Sending'**
  String get messageStatusPending;

  /// Screen-reader status of a message the server accepted.
  ///
  /// In en, this message translates to:
  /// **'Sent'**
  String get messageStatusSent;

  /// Screen-reader status of a message the peer received.
  ///
  /// In en, this message translates to:
  /// **'Delivered'**
  String get messageStatusDelivered;

  /// Screen-reader status of a message the peer read.
  ///
  /// In en, this message translates to:
  /// **'Read'**
  String get messageStatusRead;

  /// Screen-reader status of a message that failed permanently.
  ///
  /// In en, this message translates to:
  /// **'Not sent'**
  String get messageStatusFailed;

  /// Hint on a failed message that can be sent again.
  ///
  /// In en, this message translates to:
  /// **'Tap to retry'**
  String get messageTapToRetry;

  /// Placeholder for a message the sender deleted.
  ///
  /// In en, this message translates to:
  /// **'This message was removed'**
  String get messageRemoved;

  /// Shown while the chat engine is not connected to the app yet.
  ///
  /// In en, this message translates to:
  /// **'Chat is coming soon'**
  String get chatComingSoon;

  /// Explains the chat empty state.
  ///
  /// In en, this message translates to:
  /// **'Messages arrive here once the engine is connected.'**
  String get chatComingSoonBody;

  /// Title of the chats tab.
  ///
  /// In en, this message translates to:
  /// **'Chats'**
  String get chatsTitle;

  /// Title of the settings tab.
  ///
  /// In en, this message translates to:
  /// **'Settings'**
  String get settingsTitle;

  /// Title of the screen shown after creating an account.
  ///
  /// In en, this message translates to:
  /// **'Check your email'**
  String get checkEmailTitle;

  /// Next step after creating an account.
  ///
  /// In en, this message translates to:
  /// **'We sent a verification token to {email}. Paste it on the next screen to finish.'**
  String checkEmailBody(String email);

  /// Button that moves to the next step of a flow.
  ///
  /// In en, this message translates to:
  /// **'Continue'**
  String get actionContinue;

  /// Empty state of the chats list.
  ///
  /// In en, this message translates to:
  /// **'No chats yet'**
  String get chatsEmpty;

  /// Explains how to get the first chat.
  ///
  /// In en, this message translates to:
  /// **'Start a conversation with someone\'s handle.'**
  String get chatsEmptyBody;

  /// Title of the new chat screen.
  ///
  /// In en, this message translates to:
  /// **'New chat'**
  String get newChatTitle;

  /// Explanation on the new chat screen.
  ///
  /// In en, this message translates to:
  /// **'Enter the handle of the person you want to talk to.'**
  String get newChatHint;

  /// Shown when the handle entered is the signed-in user.
  ///
  /// In en, this message translates to:
  /// **'That is your own handle.'**
  String get newChatSelf;

  /// Button that opens a direct conversation.
  ///
  /// In en, this message translates to:
  /// **'Start chat'**
  String get actionStartChat;

  /// Tooltip of the button that opens the new chat screen.
  ///
  /// In en, this message translates to:
  /// **'New chat'**
  String get actionNewChat;

  /// Placeholder of the message composer.
  ///
  /// In en, this message translates to:
  /// **'Message'**
  String get composerHint;

  /// Tooltip of the composer send button.
  ///
  /// In en, this message translates to:
  /// **'Send'**
  String get actionSend;

  /// Shown while the chat engine is not wired to the app.
  ///
  /// In en, this message translates to:
  /// **'Chat is coming soon'**
  String get chatUnavailable;

  /// Explains the chat placeholder.
  ///
  /// In en, this message translates to:
  /// **'Messages will appear here once the engine is connected.'**
  String get chatUnavailableBody;

  /// Inline error when a required field is empty.
  ///
  /// In en, this message translates to:
  /// **'This is required.'**
  String get validationRequired;

  /// Helper under the server address field.
  ///
  /// In en, this message translates to:
  /// **'Only change this if you run your own Relay server.'**
  String get fieldServerAddressHint;

  /// Screen-reader label of the unread badge on a conversation.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 unread message} other{{count} unread messages}}'**
  String unreadMessages(int count);

  /// Short line under the app name on the sign-in screens.
  ///
  /// In en, this message translates to:
  /// **'Private one-to-one messaging.'**
  String get appTagline;

  /// The lowercase wordmark next to the brand mark (ADR-030). Not translated.
  ///
  /// In en, this message translates to:
  /// **'relay'**
  String get brandWordmark;

  /// Tooltip of the button that clears a search field.
  ///
  /// In en, this message translates to:
  /// **'Clear'**
  String get a11yClear;

  /// Screen-reader value of the 6-digit code field; the digits themselves are never read.
  ///
  /// In en, this message translates to:
  /// **'{entered} of {length} digits entered'**
  String a11yCodeProgress(int entered, int length);

  /// Screen-reader label of a multi-step progress bar.
  ///
  /// In en, this message translates to:
  /// **'Step {step} of {count}'**
  String a11yStepProgress(int step, int count);

  /// Chat-row preview of your own last message.
  ///
  /// In en, this message translates to:
  /// **'You: {preview}'**
  String uiPreviewSelf(String preview);

  /// Chat-row preview and bubble text of a parked (removed) message.
  ///
  /// In en, this message translates to:
  /// **'Message removed'**
  String get uiMessageRemoved;

  /// Chat-row preview when your last message failed to send.
  ///
  /// In en, this message translates to:
  /// **'Not sent'**
  String get uiNotSent;

  /// Day chip in a chat for messages sent today (design/11 §8).
  ///
  /// In en, this message translates to:
  /// **'Today'**
  String get uiToday;

  /// Chat-row time and day chip for yesterday (design/11 §8).
  ///
  /// In en, this message translates to:
  /// **'Yesterday'**
  String get uiYesterday;

  /// Shown on the boot screen when restoring the session takes longer than 1.5 s (design/13 §1).
  ///
  /// In en, this message translates to:
  /// **'Getting things ready…'**
  String get bootLoading;

  /// Loading state of the devices screen (design/15 §2).
  ///
  /// In en, this message translates to:
  /// **'Loading your devices'**
  String get devicesLoading;

  /// Title of the You hub and tooltip of the avatar that opens it (design/12 §1, design/15 §1).
  ///
  /// In en, this message translates to:
  /// **'You'**
  String get youTitle;

  /// Subtitle of the Devices row on You (design/15 §1).
  ///
  /// In en, this message translates to:
  /// **'Where you\'re signed in'**
  String get youDevicesSubtitle;

  /// Subtitle of the Settings row on You (design/15 §1).
  ///
  /// In en, this message translates to:
  /// **'Server, about, licenses'**
  String get youSettingsSubtitle;

  /// Title of the licenses screen and its row in Settings (design/15 §3).
  ///
  /// In en, this message translates to:
  /// **'Open-source licenses'**
  String get licensesTitle;

  /// Welcome screen title (design/13 §2).
  ///
  /// In en, this message translates to:
  /// **'Pass it on.'**
  String get welcomeTitle;

  /// Welcome screen body (design/13 §2).
  ///
  /// In en, this message translates to:
  /// **'Private one-to-one chats that always get there.'**
  String get welcomeBody;

  /// Body of the blocking update-required screen (design/12 §5, design/13 §10).
  ///
  /// In en, this message translates to:
  /// **'This version of Relay can\'t talk to the server any more. Install the latest version to keep chatting.'**
  String get updateRequiredBody;

  /// Subtitle of the read-only server row in Settings (design/15 §3).
  ///
  /// In en, this message translates to:
  /// **'Sign out to change the server.'**
  String get settingsServerLocked;

  /// Server row in Settings when no address is stored.
  ///
  /// In en, this message translates to:
  /// **'No server set'**
  String get settingsServerUnknown;

  /// Intro under the Devices title: how many devices are signed in, and the 5-device limit (design/15 §2, UID-016).
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{You\'re signed in on 1 device.} other{You\'re signed in on {count} devices.}} Relay allows up to 5.'**
  String devicesBody(int count);

  /// Section title above the device the app is running on (design/15 §2).
  ///
  /// In en, this message translates to:
  /// **'This device'**
  String get devicesThisSection;

  /// Subtitle of this device's row on Devices (design/15 §2).
  ///
  /// In en, this message translates to:
  /// **'Active now'**
  String get devicesActiveNow;

  /// Section title above the account's other signed-in devices (design/15 §2).
  ///
  /// In en, this message translates to:
  /// **'Other devices'**
  String get devicesOtherSection;

  /// Subtitle of another device's row; relative is a chat-row style time such as 14:02, Yesterday or Mar 3 (design/15 §2).
  ///
  /// In en, this message translates to:
  /// **'Last active {relative}'**
  String devicesLastSeen(String relative);

  /// Shown in Other devices when this is the only signed-in device (design/15 §2).
  ///
  /// In en, this message translates to:
  /// **'No other devices. Sign in on another phone and it\'ll show up here.'**
  String get devicesOnlyThis;

  /// Snackbar after another device was signed out (design/15 §2).
  ///
  /// In en, this message translates to:
  /// **'{name} signed out.'**
  String devicesRevoked(String name);

  /// Section title above the read-only server row in Settings (design/15 §3).
  ///
  /// In en, this message translates to:
  /// **'Server'**
  String get settingsServerSection;

  /// Section title above version, licenses and technical details in Settings (design/15 §3).
  ///
  /// In en, this message translates to:
  /// **'About'**
  String get settingsAboutSection;

  /// The app version row in Settings; version is the release tag or 'dev' (design/15 §3).
  ///
  /// In en, this message translates to:
  /// **'Version {version}'**
  String settingsVersion(String version);
}

class _AppLocalizationsDelegate
    extends LocalizationsDelegate<AppLocalizations> {
  const _AppLocalizationsDelegate();

  @override
  Future<AppLocalizations> load(Locale locale) {
    return SynchronousFuture<AppLocalizations>(lookupAppLocalizations(locale));
  }

  @override
  bool isSupported(Locale locale) =>
      <String>['en'].contains(locale.languageCode);

  @override
  bool shouldReload(_AppLocalizationsDelegate old) => false;
}

AppLocalizations lookupAppLocalizations(Locale locale) {
  // Lookup logic when only language code is specified.
  switch (locale.languageCode) {
    case 'en':
      return AppLocalizationsEn();
  }

  throw FlutterError(
    'AppLocalizations.delegate failed to load unsupported locale "$locale". This is likely '
    'an issue with the localizations generation tool. Please file an issue '
    'on GitHub with a reproducible sample app and the gen-l10n configuration '
    'that was used.',
  );
}
