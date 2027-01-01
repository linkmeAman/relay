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
  /// **'Welcome back'**
  String get signInTitle;

  /// Label of the server address field under Advanced.
  ///
  /// In en, this message translates to:
  /// **'Server address'**
  String get fieldServerAddress;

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

  /// Label of the new password field on the reset screen.
  ///
  /// In en, this message translates to:
  /// **'New password'**
  String get fieldNewPassword;

  /// Label of the password field next to the email code (design/13 §4.4, §6; ADR-051).
  ///
  /// In en, this message translates to:
  /// **'Choose your password'**
  String get fieldChoosePassword;

  /// Explains the password field next to the email code (design/13 §4.4, ADR-051).
  ///
  /// In en, this message translates to:
  /// **'Choose the password you will use to sign in. This replaces any password entered before email verification.'**
  String get verifyPasswordNote;

  /// Shown with the email code: signing up does not reserve the handle (design/13 §4.4, ADR-050).
  ///
  /// In en, this message translates to:
  /// **'Your username is secured only after verification.'**
  String get verifyHandleNote;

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

  /// The one button that submits the email code with the chosen password (design/13 §4.4, §6; ADR-051).
  ///
  /// In en, this message translates to:
  /// **'Verify email and set password'**
  String get actionVerifyEmailSetPassword;

  /// Button that sets the new password.
  ///
  /// In en, this message translates to:
  /// **'Set new password'**
  String get actionSetNewPassword;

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

  /// Destructive action offered when local chat storage cannot open.
  ///
  /// In en, this message translates to:
  /// **'Reset local data on this device'**
  String get actionResetLocalData;

  /// Warning before resetting local chat data.
  ///
  /// In en, this message translates to:
  /// **'Unsent messages and text, saved messages, reminders and this account\'s Campfire progress will be removed from this phone. Other messages are downloaded again from the server. If this device is full, free some space and try again first.'**
  String get resetLocalDataBody;

  /// Confirms resetting local chat data.
  ///
  /// In en, this message translates to:
  /// **'Reset'**
  String get actionReset;

  /// Inline error when the handle does not match the server rule.
  ///
  /// In en, this message translates to:
  /// **'Use 3-32 lower-case letters, numbers or underscores.'**
  String get validationHandleInvalid;

  /// Inline error when the email is not syntactically valid.
  ///
  /// In en, this message translates to:
  /// **'That doesn\'t look like an email address.'**
  String get validationEmailInvalid;

  /// Inline error when the password is shorter than the server allows.
  ///
  /// In en, this message translates to:
  /// **'Use at least 10 characters.'**
  String get validationPasswordLength;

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

  /// Body of the sign-out confirmation on You (design/15 §1) and on the storage error of Chats (design/14 §1).
  ///
  /// In en, this message translates to:
  /// **'You\'ll need your username and password to sign back in. Your chats stay on the server. Unsent text on this phone is removed.'**
  String get signOutBody;

  /// Banner shown once the connection has been offline for two seconds.
  ///
  /// In en, this message translates to:
  /// **'Connecting…'**
  String get connectionBanner;

  /// The server rejected the handle and password.
  ///
  /// In en, this message translates to:
  /// **'Wrong username or password.'**
  String get errorInvalidCredentials;

  /// handle_taken on sign-up, naming the username (design/13 §4.1).
  ///
  /// In en, this message translates to:
  /// **'@{handle} is taken. Try another.'**
  String errorHandleTaken(String handle);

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
  /// **'You\'re signed in on 5 devices, the most Relay allows. Remove one from another phone (You → Devices), or reset your password to sign out everywhere.'**
  String get errorDeviceLimit;

  /// The server rate-limited the action, such as sign-in (SEC-018).
  ///
  /// In en, this message translates to:
  /// **'Too many attempts. Wait a moment and try again.'**
  String get errorRateLimited;

  /// A lookup or conversation target does not exist.
  ///
  /// In en, this message translates to:
  /// **'No user matches that username.'**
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
  /// **'Your local data couldn\'t be opened. Try again.'**
  String get errorStorage;

  /// Fallback for an internal or unknown error.
  ///
  /// In en, this message translates to:
  /// **'Something went wrong. Try again.'**
  String get errorUnexpected;

  /// Blocking notice when the client protocol version is unsupported.
  ///
  /// In en, this message translates to:
  /// **'Update required'**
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

  /// Settings section for account controls.
  ///
  /// In en, this message translates to:
  /// **'Account'**
  String get settingsAccountSection;

  /// Account deletion screen and action title.
  ///
  /// In en, this message translates to:
  /// **'Delete account'**
  String get deleteAccountTitle;

  /// Consequences of deleting an account.
  ///
  /// In en, this message translates to:
  /// **'You are signed out at once on all your devices. Your password, sessions, devices and their notification details are removed, and unsent text on all of them too.\n\nIn your chats, others see \"Message deleted\" from \"Deleted user\". The server keeps your sent messages hidden; they are not erased automatically. Messages already on another copy of the app can\'t be recalled.\n\nYour username and email can be used again for a new account.\n\nThis can\'t be undone.'**
  String get deleteAccountExplanation;

  /// Password field error after a refused deletion.
  ///
  /// In en, this message translates to:
  /// **'Wrong password.'**
  String get deleteAccountWrongPassword;

  /// Deletion is disabled on this server.
  ///
  /// In en, this message translates to:
  /// **'This server doesn\'t offer account deletion.'**
  String get deleteAccountUnavailable;

  /// Deletion outcome could not be confirmed.
  ///
  /// In en, this message translates to:
  /// **'Relay couldn\'t confirm whether your account was deleted. You can try again.'**
  String get deleteAccountUnknown;

  /// Under the disabled Delete account button while the password field is empty (design/15 §5).
  ///
  /// In en, this message translates to:
  /// **'Enter your password first.'**
  String get deleteAccountNeedsPassword;

  /// Title of the settings tab.
  ///
  /// In en, this message translates to:
  /// **'Settings'**
  String get settingsTitle;

  /// Explains how to get the first chat.
  ///
  /// In en, this message translates to:
  /// **'Start a chat with a friend\'s username. Messages can wait to send while you\'re offline.'**
  String get chatsEmptyBody;

  /// Title of the new chat screen.
  ///
  /// In en, this message translates to:
  /// **'New chat'**
  String get newChatTitle;

  /// Button that opens a direct conversation.
  ///
  /// In en, this message translates to:
  /// **'Start a chat'**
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

  /// Chat-row preview and bubble text of a deleted message.
  ///
  /// In en, this message translates to:
  /// **'Message deleted'**
  String get uiMessageRemoved;

  /// Chat-row preview when your last message failed to send.
  ///
  /// In en, this message translates to:
  /// **'Not sent'**
  String get uiNotSent;

  /// Word before your unsent text in a chat row; the text follows on its own.
  ///
  /// In en, this message translates to:
  /// **'Draft:'**
  String get uiDraft;

  /// What a screen reader says for your unsent text in a chat row.
  ///
  /// In en, this message translates to:
  /// **'Draft: {preview}'**
  String uiPreviewDraft(String preview);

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

  /// Loading state of the chat list (design/14 §1).
  ///
  /// In en, this message translates to:
  /// **'Loading your chats'**
  String get chatsLoading;

  /// Empty chat list title when the own username is not known yet (design/14 §1).
  ///
  /// In en, this message translates to:
  /// **'No chats yet'**
  String get chatsEmptyTitle;

  /// Empty chat list title with the own username (design/14 §1).
  ///
  /// In en, this message translates to:
  /// **'Welcome, @{handle}!'**
  String chatsEmptyTitleNamed(String handle);

  /// Chat row preview of a chat without messages (design/14 §1).
  ///
  /// In en, this message translates to:
  /// **'No messages yet'**
  String get chatRowNoMessages;

  /// Screen-reader label of one chat row (design/14 §1).
  ///
  /// In en, this message translates to:
  /// **'{handle}, {unread, plural, =0{} =1{1 unread message, } other{{unread} unread messages, }}{time}, {preview}'**
  String chatRowSemantics(
    String handle,
    int unread,
    String time,
    String preview,
  );

  /// Row of the chat row long-press sheet (design/14 §1).
  ///
  /// In en, this message translates to:
  /// **'Copy username'**
  String get actionCopyUsername;

  /// Snackbar when the phone refused to copy a username (design/14 §3.6).
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t copy username.'**
  String get usernameCopyFailed;

  /// Snackbar after copying a username (design/14 §1).
  ///
  /// In en, this message translates to:
  /// **'Username copied.'**
  String get usernameCopied;

  /// Connection banner while the engine catches up (design/12 §5).
  ///
  /// In en, this message translates to:
  /// **'Updating…'**
  String get connectionUpdating;

  /// Connection banner while offline (design/12 §5).
  ///
  /// In en, this message translates to:
  /// **'Waiting for network…'**
  String get connectionOffline;

  /// Connection banner while the engine waits on a server that can't finish a resync until it is updated (ADR-029).
  ///
  /// In en, this message translates to:
  /// **'This server needs an update to finish syncing. Ask its owner to update it.'**
  String get connectionServerUpdateNeeded;

  /// Tappable connection banner after a newer connection of this device replaced this one (close 4012, ADR-040). The session is kept; tapping reconnects.
  ///
  /// In en, this message translates to:
  /// **'This device connected elsewhere. Tap to reconnect.'**
  String get connectionReplaced;

  /// Screen-reader hint for what tapping the replaced-connection banner does (ADR-040).
  ///
  /// In en, this message translates to:
  /// **'Reconnect'**
  String get connectionReconnect;

  /// Tappable connection banner after the server rejected three connection attempts that used refreshed credentials (ADR-042, UID-023). The session is kept; tapping retries. No sign-out and no modal.
  ///
  /// In en, this message translates to:
  /// **'Can\'t connect – Retry'**
  String get connectionFailed;

  /// Screen-reader hint for what tapping the can't-connect banner does (ADR-042).
  ///
  /// In en, this message translates to:
  /// **'Retry'**
  String get connectionRetry;

  /// Hint of the New chat search field, after the @ prefix (design/14 §2).
  ///
  /// In en, this message translates to:
  /// **'friend_username'**
  String get newChatSearchHint;

  /// Label for the signed-in username on New chat.
  ///
  /// In en, this message translates to:
  /// **'Your username'**
  String get newChatYourUsername;

  /// Helper under the empty New chat field (design/14 §2).
  ///
  /// In en, this message translates to:
  /// **'Relay finds people by their exact username. Ask your friend for theirs.'**
  String get newChatHelp;

  /// New chat while a lookup is in flight (design/14 §2).
  ///
  /// In en, this message translates to:
  /// **'Looking for @{handle}…'**
  String newChatSearching(String handle);

  /// Preview line of the New chat result row (design/14 §2).
  ///
  /// In en, this message translates to:
  /// **'Tap to start chatting'**
  String get newChatTapToStart;

  /// New chat when the username is your own (design/14 §2).
  ///
  /// In en, this message translates to:
  /// **'That\'s you!'**
  String get newChatSelfTitle;

  /// New chat body when the username is your own (design/14 §2).
  ///
  /// In en, this message translates to:
  /// **'Try a friend\'s username instead.'**
  String get newChatSelfBody;

  /// New chat when no account holds the username (design/14 §2).
  ///
  /// In en, this message translates to:
  /// **'No one\'s using @{handle}'**
  String newChatNotFoundTitle(String handle);

  /// New chat body when no account holds the username (design/14 §2).
  ///
  /// In en, this message translates to:
  /// **'Check the spelling, or ask your friend to sign up first.'**
  String get newChatNotFoundBody;

  /// Chat header when this device doesn't hold the chat (design/14 §3.1).
  ///
  /// In en, this message translates to:
  /// **'Chat'**
  String get conversationFallbackTitle;

  /// Loading state of a chat (design/14 §3.2).
  ///
  /// In en, this message translates to:
  /// **'Loading messages'**
  String get conversationLoading;

  /// Non-blocking notice above a chat whose history read failed; cached and pending messages still show (UID-017, ADR-010).
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t load the message history. Showing what\'s on this device.'**
  String get conversationHistoryUnavailable;

  /// Empty chat title (design/14 §3.2).
  ///
  /// In en, this message translates to:
  /// **'Say hi to @{handle}'**
  String conversationEmptyTitle(String handle);

  /// Empty chat body (design/14 §3.2).
  ///
  /// In en, this message translates to:
  /// **'Write a message to start the conversation.'**
  String get conversationEmptyBody;

  /// Divider above the first unread message when a chat opens (design/11 §5).
  ///
  /// In en, this message translates to:
  /// **'New messages'**
  String get conversationNewMessages;

  /// Tooltip of the button that scrolls a chat to its newest message (design/14 §3.2).
  ///
  /// In en, this message translates to:
  /// **'Jump to latest'**
  String get actionJumpToLatest;

  /// Screen-reader label of the jump-to-latest badge (design/14 §3.2).
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 new message} other{{count} new messages}}'**
  String jumpToLatestBadge(int count);

  /// Name shown for a deleted account.
  ///
  /// In en, this message translates to:
  /// **'Deleted user'**
  String get deletedUser;

  /// Notice that messages cannot be sent to a deleted account.
  ///
  /// In en, this message translates to:
  /// **'You can\'t message this user.'**
  String get deletedCannotMessage;

  /// Screen-reader label for opening chat info using the displayed name.
  ///
  /// In en, this message translates to:
  /// **'Chat info for {name}'**
  String chatInfoForName(String name);

  /// Tooltip of the three-dot button of a chat (design/14 §3.1).
  ///
  /// In en, this message translates to:
  /// **'More chat options'**
  String get moreChatOptions;

  /// Title of the sheet behind the three-dot button of a chat (design/14 §3.1).
  ///
  /// In en, this message translates to:
  /// **'Chat options'**
  String get chatOptionsTitle;

  /// Title of the info page of a chat, and the row that opens it (design/14 §3.6).
  ///
  /// In en, this message translates to:
  /// **'Chat info'**
  String get chatInfoTitle;

  /// Loading state of the info page of a chat (design/14 §3.6).
  ///
  /// In en, this message translates to:
  /// **'Loading chat info…'**
  String get chatInfoLoading;

  /// Error state of the info page of a chat (design/14 §3.6).
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t load chat info.'**
  String get chatInfoLoadFailed;

  /// Info page of a chat, below the name; missing when the date is unknown (design/14 §3.6).
  ///
  /// In en, this message translates to:
  /// **'Chat started on {date}'**
  String chatStartedOn(String date);

  /// Info page of a chat this phone does not hold (design/14 §3.6).
  ///
  /// In en, this message translates to:
  /// **'Chat unavailable.'**
  String get chatInfoUnknownTitle;

  /// Info page body of a chat this phone does not hold (design/14 §3.6).
  ///
  /// In en, this message translates to:
  /// **'This chat isn\'t available on this device.'**
  String get chatInfoUnknownBody;

  /// Title of the message long-press sheet (design/14 §3.2).
  ///
  /// In en, this message translates to:
  /// **'Message'**
  String get messageOptionsTitle;

  /// Message sheet row that copies the text (design/14 §3.2).
  ///
  /// In en, this message translates to:
  /// **'Copy text'**
  String get actionCopyText;

  /// Snackbar after copying a message (design/14 §3.2).
  ///
  /// In en, this message translates to:
  /// **'Copied.'**
  String get textCopied;

  /// Message sheet row that retries a failed send (design/14 §3.2), button under the message box (design/14 §3.3) and button that retries restoring the session (design/13 §9).
  ///
  /// In en, this message translates to:
  /// **'Try again'**
  String get actionTryAgain;

  /// Message sheet row and confirm button that delete a failed send (design/14 §3.2, UID-020).
  ///
  /// In en, this message translates to:
  /// **'Delete'**
  String get actionDeleteMessage;

  /// Title of the confirmation before deleting a failed send (UID-020).
  ///
  /// In en, this message translates to:
  /// **'Delete this message?'**
  String get deleteFailedTitle;

  /// Body of the confirmation before deleting a failed send (UID-020).
  ///
  /// In en, this message translates to:
  /// **'It was never sent, so only you can see it.'**
  String get deleteFailedBody;

  /// Status line of a failed bubble (design/11 §5, UID-020).
  ///
  /// In en, this message translates to:
  /// **'Not sent · Tap for options'**
  String get messageFailedOptions;

  /// Sender read by screen readers before your own bubbles (design/10 §12).
  ///
  /// In en, this message translates to:
  /// **'You'**
  String get messageSenderYou;

  /// Composer helper above 7,000 UTF-8 bytes (design/14 §3.3).
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 byte left} other{{count} bytes left}}'**
  String composerBytesLeft(int count);

  /// Composer error above 8,192 UTF-8 bytes (design/14 §3.3).
  ///
  /// In en, this message translates to:
  /// **'That message is too long.'**
  String get composerTooLong;

  /// Under the closed message box when the stored unsent text can't be read; next to Try again (design/14 §3.3, ADR-061).
  ///
  /// In en, this message translates to:
  /// **'Your unsent text could not be loaded.'**
  String get composerDraftUnreadable;

  /// Under the message box after saving unsent text failed (design/14 §3.3, ADR-061).
  ///
  /// In en, this message translates to:
  /// **'Not saved on this phone yet. If Relay closes now, this text is lost.'**
  String get composerDraftNotSaved;

  /// Under the message box when the unsent text is over 64 KiB (design/14 §3.3, ADR-061).
  ///
  /// In en, this message translates to:
  /// **'Too long to be kept. If Relay closes, this text is lost.'**
  String get composerDraftTooLong;

  /// Under the closed message box while nobody knows the result of a send; next to Try again (design/14 §3.3, ADR-061).
  ///
  /// In en, this message translates to:
  /// **'Relay can\'t tell yet whether this was sent.'**
  String get composerSendUnanswered;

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

  /// Note under the You header when the server can't be reached and the account details saved on this device are shown (design/15 §1).
  ///
  /// In en, this message translates to:
  /// **'Offline · showing saved details'**
  String get youOfflineSaved;

  /// Note under the You header when updating the account details failed for another reason than the network and the saved ones are shown (design/15 §1).
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t update · showing saved details'**
  String get youUpdateFailedSaved;

  /// Title of the licenses screen and its row in Settings (design/15 §3).
  ///
  /// In en, this message translates to:
  /// **'Open-source licenses'**
  String get licensesTitle;

  /// Confirmation shown after account deletion.
  ///
  /// In en, this message translates to:
  /// **'Your account was deleted.'**
  String get accountDeleted;

  /// Welcome screen title (design/13 §2).
  ///
  /// In en, this message translates to:
  /// **'Pass it on.'**
  String get welcomeTitle;

  /// Welcome screen body (design/13 §2).
  ///
  /// In en, this message translates to:
  /// **'Private one-to-one chats.'**
  String get welcomeBody;

  /// Body of the blocking update-required screen (design/12 §5, design/13 §10).
  ///
  /// In en, this message translates to:
  /// **'This version of Relay can\'t talk to the server any more. Install the latest version to keep chatting.'**
  String get updateRequiredBody;

  /// Server chip on Welcome and Sign in; opens the Server sheet (design/13 §2).
  ///
  /// In en, this message translates to:
  /// **'Server: {host}'**
  String welcomeServerChip(String host);

  /// Server chip when no usable server is saved (design/13 §2).
  ///
  /// In en, this message translates to:
  /// **'Set server'**
  String get welcomeServerMissing;

  /// Welcome banner after a remote sign-out (UID-021, design/13 §2).
  ///
  /// In en, this message translates to:
  /// **'This device was signed out. Sign in again to keep chatting.'**
  String get bannerDeviceSignedOut;

  /// Title of the Server sheet (design/13 §3).
  ///
  /// In en, this message translates to:
  /// **'Server'**
  String get serverSheetTitle;

  /// Body of the Server sheet (design/13 §3).
  ///
  /// In en, this message translates to:
  /// **'Relay connects to the server you choose. Ask the person who runs your Relay server for its address.'**
  String get serverSheetBody;

  /// Hint in the server address field (design/13 §3).
  ///
  /// In en, this message translates to:
  /// **'https://relay.example.com'**
  String get serverSheetHint;

  /// The server address is not an http/https origin (design/13 §3).
  ///
  /// In en, this message translates to:
  /// **'Enter an address like https://relay.example.com'**
  String get validationServerFormat;

  /// Release builds accept https server addresses only (design/13 §3).
  ///
  /// In en, this message translates to:
  /// **'Use an https:// address.'**
  String get validationServerHttps;

  /// Saves the server address (design/13 §3).
  ///
  /// In en, this message translates to:
  /// **'Save'**
  String get actionSave;

  /// Server change refused while credentials are stored (ADR-033).
  ///
  /// In en, this message translates to:
  /// **'Sign out before changing servers.'**
  String get serverSessionStored;

  /// Snackbar after the server address is saved (design/13 §3).
  ///
  /// In en, this message translates to:
  /// **'Server saved.'**
  String get serverSaved;

  /// Banner action that opens the Server sheet after a network failure (design/13 §4.3, §5).
  ///
  /// In en, this message translates to:
  /// **'Server'**
  String get actionServer;

  /// Label of the username field; the API calls it a handle (design/10 §7).
  ///
  /// In en, this message translates to:
  /// **'Username'**
  String get fieldUsername;

  /// Moves to the next sign-up step (design/13 §4).
  ///
  /// In en, this message translates to:
  /// **'Next'**
  String get actionNext;

  /// Sign-up step 1 title (design/13 §4.1).
  ///
  /// In en, this message translates to:
  /// **'Pick your username'**
  String get signUpHandleTitle;

  /// Sign-up step 1 body (design/13 §4.1).
  ///
  /// In en, this message translates to:
  /// **'Friends find you by it. It can\'t be changed later.'**
  String get signUpHandleBody;

  /// Helper under the sign-up username field (design/13 §4.1).
  ///
  /// In en, this message translates to:
  /// **'3–32 characters: letters, numbers and _'**
  String get signUpHandleHelper;

  /// handle_taken when the screen doesn't know which username was taken (design/13 §4.1).
  ///
  /// In en, this message translates to:
  /// **'That username is taken. Try another.'**
  String get errorUsernameTaken;

  /// handle_taken after a correct email code: nothing was changed and the code still works (design/13 §4.4, ADR-051).
  ///
  /// In en, this message translates to:
  /// **'That username is taken. Choose another; your password will be set when verification succeeds.'**
  String get errorVerifyHandleTaken;

  /// Sign-up step 2 title (design/13 §4.2).
  ///
  /// In en, this message translates to:
  /// **'What\'s your email?'**
  String get signUpEmailTitle;

  /// Sign-up step 2 body (design/13 §4.2).
  ///
  /// In en, this message translates to:
  /// **'We\'ll send a 6-digit code to confirm it\'s you. Nobody else sees your email.'**
  String get signUpEmailBody;

  /// Sign-up step 3 title (design/13 §4.3).
  ///
  /// In en, this message translates to:
  /// **'Create a password'**
  String get signUpPasswordTitle;

  /// Sign-up step 3 body (design/13 §4.3).
  ///
  /// In en, this message translates to:
  /// **'Use at least 10 characters. A short sentence works great.'**
  String get signUpPasswordBody;

  /// Live password length rule under password fields (design/13 §4.3).
  ///
  /// In en, this message translates to:
  /// **'At least 10 characters'**
  String get passwordRuleLength;

  /// The password is longer than the server allows (design/13 §4.3).
  ///
  /// In en, this message translates to:
  /// **'That\'s too long. Use 128 characters or fewer.'**
  String get validationPasswordTooLong;

  /// invalid_request on sign-up (design/13 §4.3).
  ///
  /// In en, this message translates to:
  /// **'Something in your details isn\'t right. Check them and try again.'**
  String get errorCheckDetails;

  /// internal or unknown errors on the auth screens (design/13 §4.3).
  ///
  /// In en, this message translates to:
  /// **'Something went wrong on our side. Try again.'**
  String get errorGeneric;

  /// Guidance when an email code does not arrive.
  ///
  /// In en, this message translates to:
  /// **'No code? Check your spam folder or request a new one.'**
  String get authCodeHelp;

  /// First of the two steps for resetting a password, on Forgot password.
  ///
  /// In en, this message translates to:
  /// **'Get a code by email'**
  String get authResetStepCode;

  /// Second of the two steps for resetting a password, on Forgot password.
  ///
  /// In en, this message translates to:
  /// **'Enter the code and choose a new password'**
  String get authResetStepPassword;

  /// Title of the sign-up code step (design/13 §4.4).
  ///
  /// In en, this message translates to:
  /// **'Check your inbox'**
  String get codeTitle;

  /// Body of the sign-up code step; the email is masked (design/13 §4.4).
  ///
  /// In en, this message translates to:
  /// **'Enter the 6-digit code we sent to {maskedEmail}.'**
  String codeBody(String maskedEmail);

  /// Screen-reader label of the code field (design/13 §4.4).
  ///
  /// In en, this message translates to:
  /// **'6-digit code'**
  String get codeFieldLabel;

  /// Pastes a code from the clipboard (design/13 §4.4).
  ///
  /// In en, this message translates to:
  /// **'Paste'**
  String get actionPaste;

  /// Snackbar when the clipboard holds no 6-digit code (design/13 §4.4).
  ///
  /// In en, this message translates to:
  /// **'No code found on the clipboard.'**
  String get codePasteNone;

  /// Opens the email app from the code screens (design/13 §4.4).
  ///
  /// In en, this message translates to:
  /// **'Open email app'**
  String get actionOpenEmail;

  /// Countdown before a new code may be sent; time is m:ss (design/13 §4.4).
  ///
  /// In en, this message translates to:
  /// **'Resend code in {time}'**
  String codeResendIn(String time);

  /// Sends a new code once the countdown ends (design/13 §4.4).
  ///
  /// In en, this message translates to:
  /// **'Resend code'**
  String get actionResendCode;

  /// Snackbar after a resend; never reveals whether the account exists (design/13 §4.4).
  ///
  /// In en, this message translates to:
  /// **'If that email needs a code, a new one is on its way.'**
  String get codeResent;

  /// Under a wrong-code error: sends a new code (design/13 §4.4).
  ///
  /// In en, this message translates to:
  /// **'Send a new code'**
  String get actionSendNewCode;

  /// Restarts sign-up from the code step (design/13 §4.4).
  ///
  /// In en, this message translates to:
  /// **'Wrong email? Start over'**
  String get actionStartOver;

  /// Title of the start-over dialog (design/13 §4.4).
  ///
  /// In en, this message translates to:
  /// **'Start over?'**
  String get startOverTitle;

  /// Body of the start-over dialog (design/13 §4.4).
  ///
  /// In en, this message translates to:
  /// **'Your username is secured only after verification.'**
  String get startOverBody;

  /// Confirms the start-over dialog (design/13 §4.4).
  ///
  /// In en, this message translates to:
  /// **'Start over'**
  String get startOverConfirm;

  /// Title of the dialog when leaving the code step (design/13 §4.4).
  ///
  /// In en, this message translates to:
  /// **'Verify later?'**
  String get verifyLaterTitle;

  /// Body of the verify-later dialog (design/13 §4.4).
  ///
  /// In en, this message translates to:
  /// **'You can enter a code and choose your sign-in password later from Sign in. Your username is secured only after verification.'**
  String get verifyLaterBody;

  /// Confirms leaving the code step (design/13 §4.4).
  ///
  /// In en, this message translates to:
  /// **'Verify later'**
  String get verifyLaterConfirm;

  /// Stays on the code step (design/13 §4.4).
  ///
  /// In en, this message translates to:
  /// **'Stay'**
  String get verifyLaterCancel;

  /// Shown while signing in after the code is verified (design/13 §4.5).
  ///
  /// In en, this message translates to:
  /// **'You\'re verified.'**
  String get verifiedTitle;

  /// Body of the sign-in screen (design/13 §5).
  ///
  /// In en, this message translates to:
  /// **'Sign in with your username.'**
  String get signInBody;

  /// Opens Forgot password from Sign in (design/13 §5).
  ///
  /// In en, this message translates to:
  /// **'Forgot password?'**
  String get actionForgotPassword;

  /// Moves from Sign in to sign-up (design/13 §5).
  ///
  /// In en, this message translates to:
  /// **'New here? Create account'**
  String get signInCreateAccount;

  /// Opens Verify email from Sign in and from the reset success state; always offered (design/13 §5, §8).
  ///
  /// In en, this message translates to:
  /// **'Verify email'**
  String get signInEnterCode;

  /// Success banner on Sign in after sign-up verified the email but the automatic sign-in failed (design/13 §4.5, §5).
  ///
  /// In en, this message translates to:
  /// **'Email verified. Sign in to continue.'**
  String get bannerVerifiedSignIn;

  /// Success banner on Sign in after Verify email, which knows no handle (design/13 §5, §6; ADR-051).
  ///
  /// In en, this message translates to:
  /// **'Email verified. Sign in with the password you just chose.'**
  String get bannerVerifiedChosenPassword;

  /// Banner action after device_limit (design/13 §5).
  ///
  /// In en, this message translates to:
  /// **'Reset password'**
  String get actionResetPassword;

  /// Title of the Verify email screen (design/13 §6).
  ///
  /// In en, this message translates to:
  /// **'Verify your email'**
  String get verifyLaterScreenTitle;

  /// Body of the Verify email screen (design/13 §6).
  ///
  /// In en, this message translates to:
  /// **'Enter the email you signed up with and the 6-digit code we sent.'**
  String get verifyLaterScreenBody;

  /// Sends a verification code from Verify email (design/13 §6).
  ///
  /// In en, this message translates to:
  /// **'Send me a code'**
  String get actionSendMeCode;

  /// Title of Forgot password (design/13 §7).
  ///
  /// In en, this message translates to:
  /// **'Reset your password'**
  String get forgotTitle;

  /// Body of Forgot password (design/13 §7).
  ///
  /// In en, this message translates to:
  /// **'Enter your account\'s email. We\'ll send a 6-digit code.'**
  String get forgotBody;

  /// Sends the reset code (design/13 §7).
  ///
  /// In en, this message translates to:
  /// **'Send code'**
  String get actionSendCode;

  /// Title of Reset password (design/13 §8).
  ///
  /// In en, this message translates to:
  /// **'Enter your code'**
  String get resetTitle;

  /// Body of Reset password when it was opened without an email (design/13 §8).
  ///
  /// In en, this message translates to:
  /// **'Enter your account\'s email and the 6-digit code.'**
  String get resetAskBody;

  /// Body of Reset password; the email is masked (design/13 §8).
  ///
  /// In en, this message translates to:
  /// **'If an account uses {maskedEmail}, we\'ve sent it a 6-digit code.'**
  String resetBody(String maskedEmail);

  /// Reset password success title (design/13 §8).
  ///
  /// In en, this message translates to:
  /// **'Password updated'**
  String get resetDoneTitle;

  /// Reset password success body; the same for every account (design/13 §8, ADR-051).
  ///
  /// In en, this message translates to:
  /// **'Password updated. If you haven\'t verified your email, enter a verification code and choose your sign-in password to finish.'**
  String get resetDoneBody;

  /// Title of the Restore screen (design/13 §9).
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t reach your account'**
  String get restoreTitle;

  /// Title of the sign-out dialog on Restore (design/13 §9).
  ///
  /// In en, this message translates to:
  /// **'Sign out of this device?'**
  String get restoreSignOutTitle;

  /// Body of the sign-out dialog on Restore (design/13 §9).
  ///
  /// In en, this message translates to:
  /// **'You\'ll need your username and password to sign back in. Unsent text on this phone is removed.'**
  String get restoreSignOutBody;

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

  /// Screen-reader value added to an action button while it is loading.
  ///
  /// In en, this message translates to:
  /// **'In progress'**
  String get a11yInProgress;

  /// Title shown when app startup fails.
  ///
  /// In en, this message translates to:
  /// **'Relay couldn\'t start'**
  String get startupErrorTitle;

  /// Recovery guidance when app startup fails.
  ///
  /// In en, this message translates to:
  /// **'Something went wrong while opening the app. Try again, and if it keeps happening, reinstall the app.'**
  String get startupErrorBody;

  /// Action to retry app startup.
  ///
  /// In en, this message translates to:
  /// **'Try again'**
  String get startupErrorRetry;

  /// Non-blocking warning on signed-in screens when rotated session credentials failed to write to secure storage (CE-042, SEC-027).
  ///
  /// In en, this message translates to:
  /// **'Your sign-in could not be saved on this device; you may need to sign in again next time.'**
  String get bannerCredentialsUnsaved;

  /// Non-blocking warning after sign-out when stored credentials could not be deleted from secure storage (CE-043, SEC-027).
  ///
  /// In en, this message translates to:
  /// **'Your previous sign-in could not be cleared from this device.'**
  String get bannerCredentialsNotCleared;

  /// Button that dismisses a non-blocking notice banner.
  ///
  /// In en, this message translates to:
  /// **'Dismiss'**
  String get actionDismiss;

  /// One-time non-blocking notice when local encrypted storage was rebuilt without losing pending sends (CE-025).
  ///
  /// In en, this message translates to:
  /// **'Local chat storage was repaired and your chats are syncing from the server.'**
  String get bannerStorageRecovered;

  /// One-time non-blocking notice when local encrypted storage was rebuilt with undecodable pending sends left in the .corrupt backup (CE-025, UID-016).
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{Local chat storage was rebuilt. 1 unsent message couldn\'t be recovered; an encrypted backup (.corrupt) was kept on this device.} other{Local chat storage was rebuilt. {count} unsent messages couldn\'t be recovered; an encrypted backup (.corrupt) was kept on this device.}}'**
  String bannerStorageRecoveredLost(int count);

  /// Action that blocks a person from chat info, chat options, or the block confirmation dialog (ADR-063).
  ///
  /// In en, this message translates to:
  /// **'Block'**
  String get actionBlock;

  /// Action that unblocks a person from chat info, chat options, the blocked chat bar, or Blocked people (ADR-063).
  ///
  /// In en, this message translates to:
  /// **'Unblock'**
  String get actionUnblock;

  /// Title of the confirmation dialog before blocking someone (ADR-063).
  ///
  /// In en, this message translates to:
  /// **'Block @{handle}?'**
  String blockConfirmTitle(String handle);

  /// Body of the confirmation dialog before blocking someone (ADR-063).
  ///
  /// In en, this message translates to:
  /// **'You and @{handle} can\'t message each other. The chat stays. They are not told.\n\nThey stop seeing new delivered and read marks from you.'**
  String blockConfirmBody(String handle);

  /// Notice shown in place of the message box when you blocked the other person (ADR-063).
  ///
  /// In en, this message translates to:
  /// **'You blocked @{handle}'**
  String chatBlockedBanner(String handle);

  /// Line above the message box while the server has not confirmed a block or unblock yet (ADR-063).
  ///
  /// In en, this message translates to:
  /// **'Waiting for confirmation'**
  String get contactChangePending;

  /// Message when nobody knows whether a block or unblock worked, 10 seconds after its answer was lost (ADR-063).
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t confirm. Check your connection and try again.'**
  String get contactChangeUnconfirmed;

  /// Message when the server did not block someone (ADR-063).
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t block @{handle}. Try again.'**
  String blockFailed(String handle);

  /// Message when the server did not unblock someone (ADR-063).
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t unblock @{handle}. Try again.'**
  String unblockFailed(String handle);

  /// Line under the message box while it has to stay in a chat with someone you blocked: the box still holds unsent text (ADR-063, ADR-061). The notice says why, for example that the text is not saved.
  ///
  /// In en, this message translates to:
  /// **'You blocked @{handle}. {notice}'**
  String composerBlockedNotice(String handle, String notice);

  /// Section title above Blocked people in Settings.
  ///
  /// In en, this message translates to:
  /// **'Privacy'**
  String get settingsPrivacySection;

  /// Title of the Blocked people screen and its row in Settings (ADR-063).
  ///
  /// In en, this message translates to:
  /// **'Blocked people'**
  String get blockedPeopleTitle;

  /// Loading label of the Blocked people screen (UID-017).
  ///
  /// In en, this message translates to:
  /// **'Loading blocked people'**
  String get blockedPeopleLoading;

  /// Empty state title of the Blocked people screen (UID-017).
  ///
  /// In en, this message translates to:
  /// **'No blocked people'**
  String get blockedPeopleEmptyTitle;

  /// Empty state body of the Blocked people screen (UID-017).
  ///
  /// In en, this message translates to:
  /// **'People you block can\'t message you, and you can\'t message them.'**
  String get blockedPeopleEmptyBody;

  /// Button that loads the next page of blocked people.
  ///
  /// In en, this message translates to:
  /// **'Load more'**
  String get blockedPeopleLoadMore;

  /// Loading label while fetching another page of blocked people.
  ///
  /// In en, this message translates to:
  /// **'Loading more'**
  String get blockedPeopleLoadingMore;

  /// Name for a blocked introduction whose identity is hidden.
  ///
  /// In en, this message translates to:
  /// **'Somebody from Memes'**
  String get blockedPeopleHiddenName;

  /// Snackbar after unblocking a person whose name is hidden.
  ///
  /// In en, this message translates to:
  /// **'Unblocked somebody from Memes.'**
  String get blockedPeopleHiddenUnblocked;

  /// Error after failing to unblock a person whose name is hidden.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t unblock somebody from Memes. Try again.'**
  String get blockedPeopleHiddenUnblockFailed;

  /// Snackbar shown after unblocking someone from Blocked people.
  ///
  /// In en, this message translates to:
  /// **'Unblocked @{handle}.'**
  String blockedPeopleUnblocked(String handle);

  /// Under the row "Report this person" in the chat options and in Chat info (ADR-072).
  ///
  /// In en, this message translates to:
  /// **'Tell us what is wrong. It also blocks this person.'**
  String get chatReportHelp;

  /// What a report from a chat does, before it is sent (ADR-072).
  ///
  /// In en, this message translates to:
  /// **'We get your reason and who is involved, not your messages. It also blocks this person: you can\'t write to each other. They are not told.'**
  String get chatReportExplain;

  /// Nobody knows whether the report arrived (ADR-072).
  ///
  /// In en, this message translates to:
  /// **'We don\'t know if your report arrived. Check your connection and try again.'**
  String get chatReportUnclear;

  /// The limit for reports was reached (ADR-072).
  ///
  /// In en, this message translates to:
  /// **'You sent many reports in a short time. This one was not sent. Try again later.'**
  String get chatReportTooMany;

  /// The server doesn't know the chat of a report any more (ADR-072).
  ///
  /// In en, this message translates to:
  /// **'The server no longer knows this chat. Your report was not sent.'**
  String get chatReportChatGone;

  /// The server refused a report for another reason (ADR-072).
  ///
  /// In en, this message translates to:
  /// **'Your report was not sent. Try again.'**
  String get chatReportRefused;

  /// After a report from a chat that also blocked the person (ADR-072).
  ///
  /// In en, this message translates to:
  /// **'This person is blocked: you can\'t write to each other. They are not told.'**
  String get chatReportBlocked;

  /// After a report from a chat whose person could not be blocked (ADR-072).
  ///
  /// In en, this message translates to:
  /// **'This person is not blocked: the account no longer exists or can\'t be blocked. They are not told.'**
  String get chatReportNotBlocked;

  /// Button on the page after a report from a chat (ADR-072).
  ///
  /// In en, this message translates to:
  /// **'Back to Chats'**
  String get chatReportBack;

  /// Closes a sheet that has nothing left to do.
  ///
  /// In en, this message translates to:
  /// **'Close'**
  String get actionClose;

  /// Tab label and position.
  ///
  /// In en, this message translates to:
  /// **'{label}, tab {position} of {total}'**
  String navigationTab(String label, int position, int total);

  /// Chats tab unread count.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =0{Chats} =1{Chats, 1 unread message} other{Chats, {count} unread messages}}'**
  String navigationUnread(int count);

  /// Chats navigation label.
  ///
  /// In en, this message translates to:
  /// **'Chats'**
  String get navigationChats;

  /// Title of the Memes area.
  ///
  /// In en, this message translates to:
  /// **'Memes'**
  String get tasteTitle;

  /// Shown on Memes when the area is not open yet.
  ///
  /// In en, this message translates to:
  /// **'Memes is not open right now. Your chats work as always.'**
  String get tasteUnavailable;

  /// A change was made for an old state; the screen shows the newest one (UID-041, ADR-064).
  ///
  /// In en, this message translates to:
  /// **'This was changed in the meantime, maybe on another phone. Here is how it is now.'**
  String get errorStale;

  /// Loading label of every screen of the Memes area (UID-017).
  ///
  /// In en, this message translates to:
  /// **'Loading Memes'**
  String get tasteLoading;

  /// Under tasteUnavailable for a person who still has taste data (ADR-069).
  ///
  /// In en, this message translates to:
  /// **'Your Memes data is still stored. You can delete it here.'**
  String get tasteUnavailableData;

  /// Under tasteUnavailable for a person with an open introduction (ADR-069).
  ///
  /// In en, this message translates to:
  /// **'You still have an open introduction. You can report that person here.'**
  String get tasteUnavailableIntroduction;

  /// Shown for good after the adult answer was no (ADR-064).
  ///
  /// In en, this message translates to:
  /// **'This area is not available to you. Everything else in Relay stays the same.'**
  String get tasteRefused;

  /// Headline of Memes for somebody who has not joined.
  ///
  /// In en, this message translates to:
  /// **'Find people who laugh at the same things'**
  String get tasteHeadline;

  /// Button that opens the explanation before joining.
  ///
  /// In en, this message translates to:
  /// **'See how it works'**
  String get tasteJoinStart;

  /// Title of the joining steps.
  ///
  /// In en, this message translates to:
  /// **'Join Memes'**
  String get tasteJoinTitle;

  /// Goes to the next joining step.
  ///
  /// In en, this message translates to:
  /// **'Continue'**
  String get tasteContinue;

  /// Consent text 1, approved by the owner for the first test: heading (ADR-064).
  ///
  /// In en, this message translates to:
  /// **'Before you start'**
  String get tasteConsentTitle;

  /// Consent text 1, approved by the owner for the first test: purpose.
  ///
  /// In en, this message translates to:
  /// **'Memes is for adults (18+). You sort memes, and Relay uses your answers to find people who laugh at the same things.'**
  String get tasteConsentIntro;

  /// Consent text 1, approved by the owner for the first test: bold start of tasteConsentStoredBody.
  ///
  /// In en, this message translates to:
  /// **'What is stored:'**
  String get tasteConsentStoredTitle;

  /// Consent text 1, approved by the owner for the first test: what is stored.
  ///
  /// In en, this message translates to:
  /// **'the nickname, city, language and intent you enter, up to three humour tags, and your answer to each meme. Your messages are never read for this.'**
  String get tasteConsentStoredBody;

  /// Consent text 1, approved by the owner for the first test: bold start of tasteConsentAgeBody.
  ///
  /// In en, this message translates to:
  /// **'Your age:'**
  String get tasteConsentAgeTitle;

  /// Consent text 1, approved by the owner for the first test: the age check.
  ///
  /// In en, this message translates to:
  /// **'you enter your birth date on this phone. It is not sent or stored. Only \"18 or older: yes or no\" and the date of that answer are.'**
  String get tasteConsentAgeBody;

  /// Consent text 1, approved by the owner for the first test: bold start of tasteConsentSeesBody.
  ///
  /// In en, this message translates to:
  /// **'Who sees it:'**
  String get tasteConsentSeesTitle;

  /// Consent text 1, approved by the owner for the first test: who sees what.
  ///
  /// In en, this message translates to:
  /// **'nobody sees your answers one by one. Someone you are introduced to sees your nickname and up to three memes you both liked. Your username is shown only if you both say yes.'**
  String get tasteConsentSeesBody;

  /// Consent text 1, approved by the owner for the first test: bold start of tasteConsentTrialBody.
  ///
  /// In en, this message translates to:
  /// **'This is a test:'**
  String get tasteConsentTrialTitle;

  /// Consent text 1, approved by the owner for the first test: random introductions.
  ///
  /// In en, this message translates to:
  /// **'some introductions are made at random, to check whether matching by taste really works. You are not told which ones.'**
  String get tasteConsentTrialBody;

  /// Consent text 1, approved by the owner for the first test: bold start of tasteConsentLeaveBody.
  ///
  /// In en, this message translates to:
  /// **'Pause or leave at any time:'**
  String get tasteConsentLeaveTitle;

  /// Consent text 1, approved by the owner for the first test: pausing, leaving and deletion.
  ///
  /// In en, this message translates to:
  /// **'leaving hides you at once and deletes your Memes data. If someone has an open introduction to you, they keep the card with your nickname and shared memes until it closes, at most six days. Backups are overwritten after 35 days. Your normal chats stay.'**
  String get tasteConsentLeaveBody;

  /// Consent text 1, approved by the owner for the first test: label of the consent box.
  ///
  /// In en, this message translates to:
  /// **'I have read this and agree that Relay stores and uses my answers for Memes.'**
  String get tasteConsentAgree;

  /// Consent text 1, approved by the owner for the first test: label of the separate choice, off by default; also the switch in the settings.
  ///
  /// In en, this message translates to:
  /// **'Introduce me to other people.'**
  String get tasteConsentIntroductions;

  /// Consent text 1, approved by the owner for the first test: under tasteConsentIntroductions.
  ///
  /// In en, this message translates to:
  /// **'You can sort memes without this, and change it at any time.'**
  String get tasteConsentIntroductionsHelp;

  /// Error under the consent box.
  ///
  /// In en, this message translates to:
  /// **'Tick this box to go on.'**
  String get tasteConsentMissing;

  /// Heading of the birth date step; neutral, without a hint about the age needed (ADR-064).
  ///
  /// In en, this message translates to:
  /// **'When were you born?'**
  String get tasteBirthTitle;

  /// Label of the birth date field.
  ///
  /// In en, this message translates to:
  /// **'Birth date'**
  String get tasteBirthLabel;

  /// Under the birth date field.
  ///
  /// In en, this message translates to:
  /// **'Day, month, year. The date stays on this phone.'**
  String get tasteBirthHelp;

  /// The birth date is no real past date.
  ///
  /// In en, this message translates to:
  /// **'Enter a real date, for example 24 03 1990.'**
  String get tasteBirthInvalid;

  /// Asked once when the date says under 18.
  ///
  /// In en, this message translates to:
  /// **'Is this date right?'**
  String get tasteBirthConfirmTitle;

  /// Body under tasteBirthConfirmTitle.
  ///
  /// In en, this message translates to:
  /// **'Check the birth date you entered. You can\'t change your answer later.'**
  String get tasteBirthConfirmBody;

  /// Confirms the birth date.
  ///
  /// In en, this message translates to:
  /// **'It is right'**
  String get tasteBirthConfirm;

  /// Goes back to the birth date field.
  ///
  /// In en, this message translates to:
  /// **'Change it'**
  String get tasteBirthChange;

  /// Heading of the profile fields while joining.
  ///
  /// In en, this message translates to:
  /// **'About you'**
  String get tasteAboutTitle;

  /// Label of the nickname field in Memes.
  ///
  /// In en, this message translates to:
  /// **'Nickname'**
  String get tasteNickname;

  /// Under the nickname field.
  ///
  /// In en, this message translates to:
  /// **'Only for Memes. Not your username.'**
  String get tasteNicknameHelp;

  /// Label of the city field in Memes.
  ///
  /// In en, this message translates to:
  /// **'City'**
  String get tasteCity;

  /// An empty nickname or city.
  ///
  /// In en, this message translates to:
  /// **'Fill this in to go on.'**
  String get tasteFieldRequired;

  /// A nickname or city that is too long.
  ///
  /// In en, this message translates to:
  /// **'Use at most {max} characters.'**
  String tasteFieldTooLong(int max);

  /// Heading of the intent choice.
  ///
  /// In en, this message translates to:
  /// **'What are you looking for?'**
  String get tasteLookingFor;

  /// An intent.
  ///
  /// In en, this message translates to:
  /// **'Casual talk'**
  String get tasteIntentCasual;

  /// An intent.
  ///
  /// In en, this message translates to:
  /// **'Friendship'**
  String get tasteIntentFriendship;

  /// An intent.
  ///
  /// In en, this message translates to:
  /// **'Open to anything'**
  String get tasteIntentOpen;

  /// Heading of the humour tags.
  ///
  /// In en, this message translates to:
  /// **'Your humour, up to three'**
  String get tasteHumour;

  /// A humour tag.
  ///
  /// In en, this message translates to:
  /// **'Dry'**
  String get tasteTagDry;

  /// A humour tag.
  ///
  /// In en, this message translates to:
  /// **'Absurd'**
  String get tasteTagAbsurd;

  /// A humour tag.
  ///
  /// In en, this message translates to:
  /// **'Wholesome'**
  String get tasteTagWholesome;

  /// A humour tag.
  ///
  /// In en, this message translates to:
  /// **'Dark'**
  String get tasteTagDark;

  /// A humour tag.
  ///
  /// In en, this message translates to:
  /// **'Puns'**
  String get tasteTagPuns;

  /// A humour tag.
  ///
  /// In en, this message translates to:
  /// **'Sarcastic'**
  String get tasteTagSarcastic;

  /// A humour tag.
  ///
  /// In en, this message translates to:
  /// **'Niche'**
  String get tasteTagNiche;

  /// Button that joins Memes.
  ///
  /// In en, this message translates to:
  /// **'Join'**
  String get tasteJoinAction;

  /// Button that opens the deck, and the title of the deck.
  ///
  /// In en, this message translates to:
  /// **'Sort memes'**
  String get tasteDeckOpen;

  /// Under tasteDeckOpen on the first screen.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =0{No cards left} =1{1 card left} other{{count} cards left}}'**
  String tasteCardsLeft(int count);

  /// Next to the progress bar in the deck.
  ///
  /// In en, this message translates to:
  /// **'{answered} of {needed}'**
  String tasteProgressShort(int answered, int needed);

  /// Title of the own counts, and the row that opens them.
  ///
  /// In en, this message translates to:
  /// **'Your taste'**
  String get tasteYours;

  /// Title of the introduction, and the row that opens it.
  ///
  /// In en, this message translates to:
  /// **'Introduction'**
  String get tasteIntroduction;

  /// Title of the settings of Memes, and the row that opens them.
  ///
  /// In en, this message translates to:
  /// **'Memes settings'**
  String get tasteSettings;

  /// Note while the membership is paused.
  ///
  /// In en, this message translates to:
  /// **'You are paused. Nobody is introduced to you.'**
  String get tastePausedNote;

  /// Answer to a card.
  ///
  /// In en, this message translates to:
  /// **'I like it'**
  String get tasteLike;

  /// Answer to a card.
  ///
  /// In en, this message translates to:
  /// **'Not for me'**
  String get tasteNotForMe;

  /// Goes on without an answer to a card.
  ///
  /// In en, this message translates to:
  /// **'Skip'**
  String get tasteSkip;

  /// Takes the latest answer back.
  ///
  /// In en, this message translates to:
  /// **'Undo'**
  String get tasteUndo;

  /// Above the first card.
  ///
  /// In en, this message translates to:
  /// **'Right: I like it. Left: not for me. Skip if you can\'t decide.'**
  String get tasteHint;

  /// Above the optional words after a like.
  ///
  /// In en, this message translates to:
  /// **'You liked it. Add a word if you want, or just go on.'**
  String get tasteWhyLiked;

  /// Optional word after a like.
  ///
  /// In en, this message translates to:
  /// **'So me'**
  String get tasteToneSoMe;

  /// Optional word after a like.
  ///
  /// In en, this message translates to:
  /// **'Dark but funny'**
  String get tasteToneDark;

  /// Optional word after a like.
  ///
  /// In en, this message translates to:
  /// **'Sending this to a friend'**
  String get tasteToneSending;

  /// After "Not for me".
  ///
  /// In en, this message translates to:
  /// **'Not for you. Noted.'**
  String get tasteNotedPass;

  /// After a skip.
  ///
  /// In en, this message translates to:
  /// **'Skipped. That is not an answer.'**
  String get tasteNotedSkip;

  /// After an undo.
  ///
  /// In en, this message translates to:
  /// **'Taken back. Answer this card again.'**
  String get tasteTakenBack;

  /// In place of the cards after the last one.
  ///
  /// In en, this message translates to:
  /// **'That was the last card.'**
  String get tasteLastCard;

  /// Button after the last card when some cards were skipped.
  ///
  /// In en, this message translates to:
  /// **'Show skipped memes again'**
  String get tasteShowSkipped;

  /// Answers wait on this phone to be sent.
  ///
  /// In en, this message translates to:
  /// **'Your last answers are not saved yet.'**
  String get tasteUnsaved;

  /// Tooltip of the button that sends waiting answers now (UID-009).
  ///
  /// In en, this message translates to:
  /// **'Not saved yet. Try again'**
  String get tasteSendAgain;

  /// Empty state of the deck (UID-017).
  ///
  /// In en, this message translates to:
  /// **'There are no cards yet.'**
  String get tasteNoCards;

  /// Button after the last card.
  ///
  /// In en, this message translates to:
  /// **'See your taste'**
  String get tasteSeeYours;

  /// Title of the deck, and read aloud with the card.
  ///
  /// In en, this message translates to:
  /// **'Card {position} of {total}'**
  String tastePosition(int position, int total);

  /// Title of the deck with large text.
  ///
  /// In en, this message translates to:
  /// **'{position} of {total}'**
  String tastePositionShort(int position, int total);

  /// What a screen reader says for a card (UID-009).
  ///
  /// In en, this message translates to:
  /// **'Picture: {description}'**
  String tasteReadPicture(String description);

  /// In place of a picture in the deck that failed.
  ///
  /// In en, this message translates to:
  /// **'This picture did not load. Try again, or skip it.'**
  String get tastePictureError;

  /// Tooltip of the button in place of a small picture that failed (UID-009).
  ///
  /// In en, this message translates to:
  /// **'Load the picture again'**
  String get tastePictureRetry;

  /// Headline of the own counts.
  ///
  /// In en, this message translates to:
  /// **'You liked {liked} of {total}'**
  String tasteLiked(int liked, int total);

  /// Under tasteLiked.
  ///
  /// In en, this message translates to:
  /// **'{passed} not for you, {skipped} skipped'**
  String tasteRest(int passed, int skipped);

  /// Under the own counts.
  ///
  /// In en, this message translates to:
  /// **'These are only counts, and only you see them. Relay does not guess who you are.'**
  String get tasteOnlyCounts;

  /// Section with how often each word was chosen.
  ///
  /// In en, this message translates to:
  /// **'Your words'**
  String get tasteWords;

  /// Section with the liked cards.
  ///
  /// In en, this message translates to:
  /// **'Cards you liked'**
  String get tasteLikedCards;

  /// Takes the answer to one liked card back.
  ///
  /// In en, this message translates to:
  /// **'Take back'**
  String get tasteTakeBack;

  /// Empty state of the own counts (UID-017).
  ///
  /// In en, this message translates to:
  /// **'Nothing to count yet. Swipe on a few cards first.'**
  String get tasteNoAnswers;

  /// Section with the shared cards of an introduction.
  ///
  /// In en, this message translates to:
  /// **'You both like'**
  String get tasteBothLike;

  /// When an introduction closes, in the time zone of the phone (UID-015).
  ///
  /// In en, this message translates to:
  /// **'Open until {date}, {time}'**
  String tasteClosesAt(String date, String time);

  /// Answer to an introduction.
  ///
  /// In en, this message translates to:
  /// **'Interested'**
  String get tasteInterested;

  /// Answer to an introduction.
  ///
  /// In en, this message translates to:
  /// **'Not now'**
  String get tasteNotNow;

  /// The own answer to an introduction.
  ///
  /// In en, this message translates to:
  /// **'Saved: not now. You can change it until this closes.'**
  String get tasteNotNowDone;

  /// No introduction: the next round decides.
  ///
  /// In en, this message translates to:
  /// **'Nobody right now'**
  String get tasteWaitingTitle;

  /// Under tasteWaitingTitle.
  ///
  /// In en, this message translates to:
  /// **'We look again in the next round. It can take a while, and we can\'t promise that we find somebody.'**
  String get tasteWaitingBody;

  /// No introduction: not switched on in the settings.
  ///
  /// In en, this message translates to:
  /// **'Introductions are off'**
  String get tasteSwitchedOffTitle;

  /// Under tasteSwitchedOffTitle.
  ///
  /// In en, this message translates to:
  /// **'You can switch them on in the Memes settings.'**
  String get tasteSwitchedOffBody;

  /// No introduction: the membership is paused.
  ///
  /// In en, this message translates to:
  /// **'You are paused'**
  String get tastePausedTitle;

  /// Under tastePausedTitle.
  ///
  /// In en, this message translates to:
  /// **'Nobody is introduced to you until you resume in the Memes settings.'**
  String get tastePausedBody;

  /// No introduction: fewer than 20 answers.
  ///
  /// In en, this message translates to:
  /// **'A few more cards first'**
  String get tasteNotEnoughTitle;

  /// Under tasteNotEnoughTitle.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{Answer 1 more card, then we look for somebody.} other{Answer {count} more cards, then we look for somebody.}}'**
  String tasteNotEnoughBody(int count);

  /// Shown once, right after the answer that made the match.
  ///
  /// In en, this message translates to:
  /// **'You both said yes'**
  String get tasteMatchTitle;

  /// Under tasteMatchTitle.
  ///
  /// In en, this message translates to:
  /// **'There is a chat with {nickname} now. In it you see each other\'s username.'**
  String tasteMatchBody(String nickname);

  /// Opens the chat of a match.
  ///
  /// In en, this message translates to:
  /// **'Open the chat'**
  String get tasteOpenChat;

  /// Reports the person of an introduction.
  ///
  /// In en, this message translates to:
  /// **'Report this person'**
  String get tasteReport;

  /// Under the row that reports the person of an introduction.
  ///
  /// In en, this message translates to:
  /// **'Is something wrong, such as an insulting nickname? Tell us. It also blocks this person.'**
  String get tasteReportHelp;

  /// Title above the reasons for a report.
  ///
  /// In en, this message translates to:
  /// **'Why do you report this person?'**
  String get tasteReportTitle;

  /// Above the reasons for a report.
  ///
  /// In en, this message translates to:
  /// **'Choose a reason. Nothing is sent yet.'**
  String get tasteReportChoose;

  /// Confirmation of a report.
  ///
  /// In en, this message translates to:
  /// **'Report and block this person?'**
  String get tasteReportConfirm;

  /// Body of the confirmation of a report (ADR-063).
  ///
  /// In en, this message translates to:
  /// **'We look at your report. It also blocks this person: you can\'t write to each other or be introduced again. They are not told.'**
  String get tasteReportBody;

  /// Confirms a report.
  ///
  /// In en, this message translates to:
  /// **'Report and block'**
  String get tasteReportAction;

  /// Title of the page after a report.
  ///
  /// In en, this message translates to:
  /// **'Report sent'**
  String get tasteReportSentTitle;

  /// What a report did (ADR-063). How to undo the block is in tasteReportSentUnblock.
  ///
  /// In en, this message translates to:
  /// **'This person is blocked: you can\'t write to each other or be introduced again. They are not told.'**
  String get tasteReportSentBody;

  /// Leads to the first page of Memes.
  ///
  /// In en, this message translates to:
  /// **'Back to Memes'**
  String get tasteBackToMemes;

  /// After a report.
  ///
  /// In en, this message translates to:
  /// **'Reported and blocked.'**
  String get tasteReportDone;

  /// A reason for a report.
  ///
  /// In en, this message translates to:
  /// **'Spam or advertising'**
  String get tasteReasonSpam;

  /// A reason for a report.
  ///
  /// In en, this message translates to:
  /// **'Insults or harassment'**
  String get tasteReasonHarassment;

  /// A reason for a report.
  ///
  /// In en, this message translates to:
  /// **'Seems to be under 18'**
  String get tasteReasonUnderage;

  /// A reason for a report.
  ///
  /// In en, this message translates to:
  /// **'Sexual content'**
  String get tasteReasonSexual;

  /// A reason for a report.
  ///
  /// In en, this message translates to:
  /// **'Threats'**
  String get tasteReasonThreat;

  /// A reason for a report.
  ///
  /// In en, this message translates to:
  /// **'Something else'**
  String get tasteReasonOther;

  /// Row and title of the profile in Memes.
  ///
  /// In en, this message translates to:
  /// **'Your profile'**
  String get tasteProfileEdit;

  /// Snackbar after saving the profile.
  ///
  /// In en, this message translates to:
  /// **'Profile saved.'**
  String get tasteProfileSaved;

  /// Pauses the membership.
  ///
  /// In en, this message translates to:
  /// **'Pause'**
  String get tastePause;

  /// Under tastePause.
  ///
  /// In en, this message translates to:
  /// **'Nobody is introduced to you. Your data stays.'**
  String get tastePauseSubtitle;

  /// Ends the pause.
  ///
  /// In en, this message translates to:
  /// **'Resume'**
  String get tasteResume;

  /// Leaves Memes.
  ///
  /// In en, this message translates to:
  /// **'Leave and delete my Memes data'**
  String get tasteLeave;

  /// Confirmation of leaving.
  ///
  /// In en, this message translates to:
  /// **'Leave and delete?'**
  String get tasteLeaveTitle;

  /// What is deleted and what stays (ADR-064).
  ///
  /// In en, this message translates to:
  /// **'You are hidden at once, and your profile and answers are then deleted. This can\'t be undone. If someone has an open introduction to you, they keep its card until it closes, at most six days. Backups are overwritten after 35 days. Your chats and blocks stay.'**
  String get tasteLeaveBody;

  /// Confirms leaving.
  ///
  /// In en, this message translates to:
  /// **'Leave and delete'**
  String get tasteLeaveConfirm;

  /// Snackbar after the server confirmed the leave (ADR-064).
  ///
  /// In en, this message translates to:
  /// **'You left Memes. Your data is being deleted.'**
  String get tasteLeft;

  /// No description provided for @tasteCalendar.
  ///
  /// In en, this message translates to:
  /// **'Choose in the calendar'**
  String get tasteCalendar;

  /// No description provided for @tasteNextPausedTitle.
  ///
  /// In en, this message translates to:
  /// **'You are paused'**
  String get tasteNextPausedTitle;

  /// No description provided for @tasteNextPausedBody.
  ///
  /// In en, this message translates to:
  /// **'Nobody is introduced to you until you resume.'**
  String get tasteNextPausedBody;

  /// No description provided for @tasteNextSettings.
  ///
  /// In en, this message translates to:
  /// **'Open Memes settings'**
  String get tasteNextSettings;

  /// No description provided for @tasteNextOffTitle.
  ///
  /// In en, this message translates to:
  /// **'Introductions are off'**
  String get tasteNextOffTitle;

  /// No description provided for @tasteNextOffBody.
  ///
  /// In en, this message translates to:
  /// **'You can sort memes, but you will not meet anybody until you switch introductions on.'**
  String get tasteNextOffBody;

  /// No description provided for @tasteNextSwitch.
  ///
  /// In en, this message translates to:
  /// **'Switch on in settings'**
  String get tasteNextSwitch;

  /// No description provided for @tasteNextSortTitle.
  ///
  /// In en, this message translates to:
  /// **'First, sort some memes'**
  String get tasteNextSortTitle;

  /// No description provided for @tasteNextSortBody.
  ///
  /// In en, this message translates to:
  /// **'Like the ones that make you laugh. After {needed} answers we can look for somebody with the same humour. You have {count}.'**
  String tasteNextSortBody(int needed, int count);

  /// No description provided for @tasteNextWaitTitle.
  ///
  /// In en, this message translates to:
  /// **'We are looking for somebody'**
  String get tasteNextWaitTitle;

  /// No description provided for @tasteNextWaitBody.
  ///
  /// In en, this message translates to:
  /// **'You don\'t have to do anything. When we find somebody who laughs at the same things, they appear here. It can take a while, and we can\'t promise it.'**
  String get tasteNextWaitBody;

  /// No description provided for @tasteNextNoTitle.
  ///
  /// In en, this message translates to:
  /// **'You said: not now'**
  String get tasteNextNoTitle;

  /// No description provided for @tasteNextNoBody.
  ///
  /// In en, this message translates to:
  /// **'You can change your answer until this introduction closes.'**
  String get tasteNextNoBody;

  /// No description provided for @tasteIntroOffHelp.
  ///
  /// In en, this message translates to:
  /// **'Off: you can sort memes, but you will not meet anybody.'**
  String get tasteIntroOffHelp;

  /// No description provided for @tasteHowOne.
  ///
  /// In en, this message translates to:
  /// **'Sort memes.'**
  String get tasteHowOne;

  /// No description provided for @tasteHowTwo.
  ///
  /// In en, this message translates to:
  /// **'We look for somebody who laughs at the same things.'**
  String get tasteHowTwo;

  /// No description provided for @tasteHowThree.
  ///
  /// In en, this message translates to:
  /// **'You both say yes, and a chat opens.'**
  String get tasteHowThree;

  /// Name of the first of the three steps in Memes.
  ///
  /// In en, this message translates to:
  /// **'Sort memes'**
  String get tasteStepSort;

  /// Name of the second step: Relay looks for somebody.
  ///
  /// In en, this message translates to:
  /// **'We look'**
  String get tasteStepLook;

  /// Name of the third step: an introduction.
  ///
  /// In en, this message translates to:
  /// **'Meet'**
  String get tasteStepMeet;

  /// State of a step, read out after its name.
  ///
  /// In en, this message translates to:
  /// **'done'**
  String get tasteStepDone;

  /// State of a step, read out after its name.
  ///
  /// In en, this message translates to:
  /// **'now'**
  String get tasteStepNow;

  /// State of a step, read out after its name.
  ///
  /// In en, this message translates to:
  /// **'still to come'**
  String get tasteStepLater;

  /// Under tasteHowOne.
  ///
  /// In en, this message translates to:
  /// **'Say which ones make you laugh.'**
  String get tasteHowOneHelp;

  /// Under tasteHowTwo.
  ///
  /// In en, this message translates to:
  /// **'It can take a while, and we can\'t promise it.'**
  String get tasteHowTwoHelp;

  /// Under tasteHowThree.
  ///
  /// In en, this message translates to:
  /// **'Until then they only see your nickname and memes you both like.'**
  String get tasteHowThreeHelp;

  /// Beside the next card, once there are enough answers.
  ///
  /// In en, this message translates to:
  /// **'More answers make it easier to find somebody.'**
  String get tasteMoreHelps;

  /// Under the row that opens the own counts.
  ///
  /// In en, this message translates to:
  /// **'Your counts. Only you see them.'**
  String get tasteYoursHelp;

  /// Above the full progress bar.
  ///
  /// In en, this message translates to:
  /// **'You have enough answers. Go on if you like.'**
  String get tasteProgressDone;

  /// After the last card, for somebody with enough answers.
  ///
  /// In en, this message translates to:
  /// **'When we find somebody, you see them in Memes.'**
  String get tasteLastCardNext;

  /// The chosen reason, in the confirmation of a report.
  ///
  /// In en, this message translates to:
  /// **'Reason: {reason}'**
  String tasteReportReason(String reason);

  /// After a report: what happens next.
  ///
  /// In en, this message translates to:
  /// **'We look at your report.'**
  String get tasteReportSentNext;

  /// After a report: how to unblock.
  ///
  /// In en, this message translates to:
  /// **'To unblock, open You > Settings > Blocked people.'**
  String get tasteReportSentUnblock;

  /// After a report.
  ///
  /// In en, this message translates to:
  /// **'In danger? Call your local emergency number.'**
  String get tasteReportSentDanger;

  /// The own profile in one line, in the Memes settings.
  ///
  /// In en, this message translates to:
  /// **'{nickname}, {city}'**
  String tasteProfileSummary(String nickname, String city);

  /// Under the row that leaves Memes.
  ///
  /// In en, this message translates to:
  /// **'Hides you at once. This can\'t be undone.'**
  String get tasteLeaveHelp;

  /// Under the full progress bar when no card is left to sort.
  ///
  /// In en, this message translates to:
  /// **'You have enough answers.'**
  String get tasteProgressFull;

  /// What a screen reader says for the button tasteTakeBack, so that it names its card. The description is the one of tasteReadPicture.
  ///
  /// In en, this message translates to:
  /// **'Take back: {description}'**
  String tasteTakeBackOf(String description);

  /// What a tap on a small picture does, for a screen reader.
  ///
  /// In en, this message translates to:
  /// **'Show it larger'**
  String get tasteEnlarge;

  /// Small mark on the block about somebody who was just found.
  ///
  /// In en, this message translates to:
  /// **'New'**
  String get tasteFoundNew;

  /// Memes: somebody was found and waits for an answer.
  ///
  /// In en, this message translates to:
  /// **'We found somebody'**
  String get tasteFoundTitle;

  /// Above up to three small memes that both people like.
  ///
  /// In en, this message translates to:
  /// **'You both like these:'**
  String get tasteFoundBoth;

  /// Button that opens the introduction.
  ///
  /// In en, this message translates to:
  /// **'Meet {nickname}'**
  String tasteMeet(String nickname);

  /// Leads to the cards for somebody with enough answers.
  ///
  /// In en, this message translates to:
  /// **'Sort more memes'**
  String get tasteSortMore;

  /// Title of the card with the way to more memes.
  ///
  /// In en, this message translates to:
  /// **'While you wait'**
  String get tasteWhileYouWait;

  /// First page of Memes after the own yes. It must not hint at the other answer.
  ///
  /// In en, this message translates to:
  /// **'You said yes to {nickname}'**
  String tasteSaidYes(String nickname);

  /// Below tasteSaidYes.
  ///
  /// In en, this message translates to:
  /// **'If {nickname} says yes too, a chat opens here. They only find out if you both say yes.'**
  String tasteSaidYesBody(String nickname);

  /// Button that opens an introduction that was answered.
  ///
  /// In en, this message translates to:
  /// **'See {nickname} again'**
  String tasteSeeAgain(String nickname);

  /// A match.
  ///
  /// In en, this message translates to:
  /// **'You and {nickname} both said yes'**
  String tasteBothYes(String nickname);

  /// Below tasteBothYes.
  ///
  /// In en, this message translates to:
  /// **'Say hello. In the chat you see each other\'s username.'**
  String get tasteBothYesBody;

  /// Button of the banner above the cards that tells about somebody.
  ///
  /// In en, this message translates to:
  /// **'See'**
  String get tasteSee;

  /// Introduction before the answer.
  ///
  /// In en, this message translates to:
  /// **'If you both say yes, a chat opens. They only find out if you both say yes.'**
  String get tasteIntroBefore;

  /// Introduction after the own yes. It must not hint at the other answer.
  ///
  /// In en, this message translates to:
  /// **'You said yes'**
  String get tasteIntroYesTitle;

  /// Below tasteIntroYesTitle.
  ///
  /// In en, this message translates to:
  /// **'If {nickname} says yes too, a chat opens.'**
  String tasteIntroYesBody(String nickname);

  /// Under the two answers of an introduction.
  ///
  /// In en, this message translates to:
  /// **'You can change your answer until it closes.'**
  String get tasteIntroChange;

  /// Above the progress bar while sorting towards the needed number of answers (ADR-065).
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 more, then we look for somebody} other{{count} more, then we look for somebody}}'**
  String tasteProgressRemaining(int count);

  /// Heading after reaching the needed number of answers when introductions are on.
  ///
  /// In en, this message translates to:
  /// **'Done. Now we look for somebody'**
  String get tasteAfter20Title;

  /// Heading after reaching the needed number of answers when introductions are off or someone is already found.
  ///
  /// In en, this message translates to:
  /// **'Done sorting'**
  String get tasteAfter20DoneTitle;

  /// Body after reaching the needed number of answers when introductions are off.
  ///
  /// In en, this message translates to:
  /// **'Introductions are off. You can switch them on in the Memes settings.'**
  String get tasteAfter20OffBody;

  /// Card title after reaching the needed number of answers.
  ///
  /// In en, this message translates to:
  /// **'What happens next'**
  String get tasteAfter20NextTitle;

  /// First step in the What happens next card.
  ///
  /// In en, this message translates to:
  /// **'We look for somebody who laughs at the same things. It can take a while, and we can\'t promise it.'**
  String get tasteAfter20StepOne;

  /// Second step in the What happens next card.
  ///
  /// In en, this message translates to:
  /// **'You see them here in Memes, with the memes you both like.'**
  String get tasteAfter20StepTwo;

  /// Third step in the What happens next card.
  ///
  /// In en, this message translates to:
  /// **'If you both say yes, a chat opens.'**
  String get tasteAfter20StepThree;

  /// Title of the device appearance choice page.
  ///
  /// In en, this message translates to:
  /// **'Look'**
  String get lookTitle;

  /// Explanation of the device appearance choice.
  ///
  /// In en, this message translates to:
  /// **'Choose how Relay looks on this phone. You can change it at any time.'**
  String get lookDescription;

  /// Name of the light appearance.
  ///
  /// In en, this message translates to:
  /// **'Fresh'**
  String get lookFresh;

  /// Name of the plum appearance.
  ///
  /// In en, this message translates to:
  /// **'Sunset'**
  String get lookSunset;

  /// Name of the blue appearance.
  ///
  /// In en, this message translates to:
  /// **'Pop'**
  String get lookPop;

  /// Note that the appearance does not sync.
  ///
  /// In en, this message translates to:
  /// **'Saved on this phone only.'**
  String get lookSavedLocally;

  /// Warning when appearance could not be saved.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t save your choice on this phone. It applies until Relay closes.'**
  String get lookSaveFailed;

  /// Retry saving the appearance.
  ///
  /// In en, this message translates to:
  /// **'Try again'**
  String get lookTryAgain;

  /// Button next to the message box, and the title of its choices.
  ///
  /// In en, this message translates to:
  /// **'Add'**
  String get chatAdd;

  /// Choice for a message: make a reminder from its text.
  ///
  /// In en, this message translates to:
  /// **'Remind me'**
  String get chatRemindMe;

  /// Chat list: the newest message is a reminder for both people.
  ///
  /// In en, this message translates to:
  /// **'Reminder: {text}'**
  String chatCardReminder(String text);

  /// Chat list: the newest message says that a shared reminder is done.
  ///
  /// In en, this message translates to:
  /// **'Done: {text}'**
  String chatCardReminderDone(String text);

  /// Chat list: the newest message says that its sender solved a puzzle.
  ///
  /// In en, this message translates to:
  /// **'Campfire puzzle solved'**
  String get chatCardPuzzle;

  /// Title of the reminders page and its tile on Chats.
  ///
  /// In en, this message translates to:
  /// **'Reminders'**
  String get remindersTitle;

  /// Spoken and shown while the reminders are read.
  ///
  /// In en, this message translates to:
  /// **'Loading your reminders'**
  String get remindersLoading;

  /// Heading over the reminders that are due or overdue.
  ///
  /// In en, this message translates to:
  /// **'Now'**
  String get remindersNowHeader;

  /// Heading over the reminders that are still to come.
  ///
  /// In en, this message translates to:
  /// **'Coming up'**
  String get remindersComingUpHeader;

  /// Heading over the reminders that are done.
  ///
  /// In en, this message translates to:
  /// **'Done'**
  String get remindersDoneHeader;

  /// Row that opens and folds the done reminders.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, one{1 done} other{{count} done}}'**
  String remindersDoneCount(int count);

  /// Title when there is no reminder at all.
  ///
  /// In en, this message translates to:
  /// **'Nothing planned'**
  String get remindersEmptyTitle;

  /// Two sentences that explain reminders when there is none.
  ///
  /// In en, this message translates to:
  /// **'Write down what you don\'t want to forget, and Relay alerts you when it\'s time. In a chat you can also set a reminder for both of you.'**
  String get remindersEmptyBody;

  /// Button and sheet title for a new reminder.
  ///
  /// In en, this message translates to:
  /// **'New reminder'**
  String get remindersNew;

  /// Quiet line under the list of reminders.
  ///
  /// In en, this message translates to:
  /// **'Alerts can come some minutes late. Don\'t use them for medicine or other urgent things.'**
  String get remindersLateNote;

  /// Button that marks a reminder as done.
  ///
  /// In en, this message translates to:
  /// **'Done'**
  String get remindersActionDone;

  /// Button that moves a due reminder to a later time.
  ///
  /// In en, this message translates to:
  /// **'Later'**
  String get remindersActionLater;

  /// Title of the sheet with later times.
  ///
  /// In en, this message translates to:
  /// **'Remind me later'**
  String get remindersLaterTitle;

  /// Row and sheet title for another time.
  ///
  /// In en, this message translates to:
  /// **'Change time'**
  String get remindersActionChangeTime;

  /// Row that opens the chat a reminder came from.
  ///
  /// In en, this message translates to:
  /// **'Open the chat'**
  String get remindersActionOpenChat;

  /// Row and button that delete a reminder.
  ///
  /// In en, this message translates to:
  /// **'Delete'**
  String get remindersActionDelete;

  /// Title of the sheet with what can be done with a reminder.
  ///
  /// In en, this message translates to:
  /// **'Reminder'**
  String get remindersOptionsTitle;

  /// Spoken hint on a reminder in the list.
  ///
  /// In en, this message translates to:
  /// **'Shows what you can do'**
  String get remindersOptionsHint;

  /// Title of the question before a reminder is deleted.
  ///
  /// In en, this message translates to:
  /// **'Delete this reminder?'**
  String get remindersDeleteTitle;

  /// Body of the question before a private reminder is deleted.
  ///
  /// In en, this message translates to:
  /// **'You can\'t undo this.'**
  String get remindersDeleteBody;

  /// Body of the question before a shared reminder is deleted.
  ///
  /// In en, this message translates to:
  /// **'It\'s only taken off your own list. You can\'t undo this.'**
  String get remindersDeleteSharedBody;

  /// Short notice after a reminder was deleted.
  ///
  /// In en, this message translates to:
  /// **'Reminder deleted'**
  String get remindersDeleted;

  /// Short notice after the time was changed.
  ///
  /// In en, this message translates to:
  /// **'New time: {when}'**
  String remindersMoved(String when);

  /// Short notice after a reminder was set.
  ///
  /// In en, this message translates to:
  /// **'Reminder set: {when}'**
  String remindersSetFor(String when);

  /// Short notice after a reminder was marked done, and the card in a chat that tells it.
  ///
  /// In en, this message translates to:
  /// **'Done: {text}'**
  String remindersMarkedDone(String text);

  /// Who a reminder in the list is for.
  ///
  /// In en, this message translates to:
  /// **'only you'**
  String get remindersOnlyYou;

  /// Who a shared reminder in the list is for.
  ///
  /// In en, this message translates to:
  /// **'with {name}'**
  String remindersWithPerson(String name);

  /// Mark on the reminder whose alert was tapped.
  ///
  /// In en, this message translates to:
  /// **'From your alert'**
  String get remindersFromAlert;

  /// When a reminder was done.
  ///
  /// In en, this message translates to:
  /// **'Done: {when}'**
  String remindersDoneAt(String when);

  /// The day after today, in front of a time.
  ///
  /// In en, this message translates to:
  /// **'Tomorrow'**
  String get remindersTomorrow;

  /// A time to come. Alerts may be some minutes late, so it says around.
  ///
  /// In en, this message translates to:
  /// **'{day}, around {time}'**
  String remindersWhenAround(String day, String time);

  /// A time that is over.
  ///
  /// In en, this message translates to:
  /// **'{day}, {time}'**
  String remindersWhenPast(String day, String time);

  /// Quick time.
  ///
  /// In en, this message translates to:
  /// **'In 1 hour'**
  String get remindersInOneHour;

  /// Quick time, 18:00.
  ///
  /// In en, this message translates to:
  /// **'This evening'**
  String get remindersThisEvening;

  /// Quick time after 17:00, 21:00.
  ///
  /// In en, this message translates to:
  /// **'Tonight {time}'**
  String remindersTonight(String time);

  /// Quick time, 9:00 on the next day.
  ///
  /// In en, this message translates to:
  /// **'Tomorrow morning'**
  String get remindersTomorrowMorning;

  /// Opens the calendar and then the clock.
  ///
  /// In en, this message translates to:
  /// **'Pick a time'**
  String get remindersPickTime;

  /// Label of the text field of a new reminder.
  ///
  /// In en, this message translates to:
  /// **'What should we remember?'**
  String get remindersTextLabel;

  /// Heading over the times of a new reminder.
  ///
  /// In en, this message translates to:
  /// **'When'**
  String get remindersWhenLabel;

  /// Heading over the choice who a new reminder is for.
  ///
  /// In en, this message translates to:
  /// **'For'**
  String get remindersForLabel;

  /// Choice: the reminder is private.
  ///
  /// In en, this message translates to:
  /// **'Only me'**
  String get remindersOnlyMe;

  /// Choice: the other person of the chat can add the reminder.
  ///
  /// In en, this message translates to:
  /// **'Both of us'**
  String get remindersBothOfUs;

  /// Explains the choice Only me.
  ///
  /// In en, this message translates to:
  /// **'Only you see it.'**
  String get remindersOnlyMeNote;

  /// Explains the choice Both of us.
  ///
  /// In en, this message translates to:
  /// **'{name} gets a card in this chat and can add it.'**
  String remindersBothNote(String name);

  /// Button that saves a new reminder.
  ///
  /// In en, this message translates to:
  /// **'Set reminder'**
  String get remindersActionSet;

  /// Shown when no time was chosen.
  ///
  /// In en, this message translates to:
  /// **'Choose a time.'**
  String get remindersErrorNoTime;

  /// Shown when the text is empty.
  ///
  /// In en, this message translates to:
  /// **'Write what you want to remember.'**
  String get remindersErrorNoText;

  /// Shown when the text is too long.
  ///
  /// In en, this message translates to:
  /// **'That\'s too long. Use at most {limit} characters.'**
  String remindersErrorTextTooLong(int limit);

  /// Shown when the chosen time is over.
  ///
  /// In en, this message translates to:
  /// **'That time has passed. Choose a later one.'**
  String get remindersErrorTimePast;

  /// Shown when no more reminders can be added.
  ///
  /// In en, this message translates to:
  /// **'You have {limit} open reminders. Finish or delete one first.'**
  String remindersErrorFull(int limit);

  /// Shown when the chat takes no message.
  ///
  /// In en, this message translates to:
  /// **'You can\'t send a card to this chat. Set it only for you.'**
  String get remindersErrorCannotShare;

  /// Shown when a reminder could not be changed for another reason.
  ///
  /// In en, this message translates to:
  /// **'That didn\'t work. Try again.'**
  String get remindersErrorOther;

  /// Title of the question before the one of the system.
  ///
  /// In en, this message translates to:
  /// **'Let Relay alert you?'**
  String get remindersAlertsTitle;

  /// The one sentence before the question of the system.
  ///
  /// In en, this message translates to:
  /// **'Relay needs your permission to alert you when it\'s time.'**
  String get remindersAlertsBody;

  /// Goes on to the question of the system.
  ///
  /// In en, this message translates to:
  /// **'Continue'**
  String get remindersAlertsContinue;

  /// Closes the question without asking the system.
  ///
  /// In en, this message translates to:
  /// **'Not now'**
  String get remindersAlertsNotNow;

  /// Banner while alerts are not allowed.
  ///
  /// In en, this message translates to:
  /// **'Relay can\'t alert you. The list still works.'**
  String get remindersAlertsOff;

  /// Button on the banner that asks the system.
  ///
  /// In en, this message translates to:
  /// **'Turn on'**
  String get remindersAlertsTurnOn;

  /// Button on the banner that opens the settings of the phone.
  ///
  /// In en, this message translates to:
  /// **'Open settings'**
  String get remindersAlertsSettings;

  /// Reminders tile on Chats when something is due.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, one{1 is due} other{{count} are due}}'**
  String remindersTileDue(int count);

  /// Time of the next reminder on the tile, today.
  ///
  /// In en, this message translates to:
  /// **'around {time}'**
  String remindersTileAround(String time);

  /// Reminders tile on Chats: the next reminder.
  ///
  /// In en, this message translates to:
  /// **'{text} · {when}'**
  String remindersTileNext(String text, String when);

  /// Reminders tile on Chats when the list could not be read.
  ///
  /// In en, this message translates to:
  /// **'Open to try again'**
  String get remindersTileError;

  /// Spoken before a reminder card somebody sent.
  ///
  /// In en, this message translates to:
  /// **'Reminder from {name}'**
  String remindersCardFrom(String name);

  /// Spoken before a reminder card the person sent.
  ///
  /// In en, this message translates to:
  /// **'Your reminder'**
  String get remindersCardYours;

  /// On a reminder card that can be added.
  ///
  /// In en, this message translates to:
  /// **'For both of you.'**
  String get remindersCardForBoth;

  /// On a reminder card the person sent.
  ///
  /// In en, this message translates to:
  /// **'For both of you. {name} can add it.'**
  String remindersCardSent(String name);

  /// On a reminder card that was added.
  ///
  /// In en, this message translates to:
  /// **'It\'s on your list.'**
  String get remindersCardMine;

  /// On a reminder card after No thanks.
  ///
  /// In en, this message translates to:
  /// **'Not added. Nobody is told.'**
  String get remindersCardRefused;

  /// On a reminder card that was never added and is over.
  ///
  /// In en, this message translates to:
  /// **'This time has passed.'**
  String get remindersCardPassed;

  /// On a reminder card that is done.
  ///
  /// In en, this message translates to:
  /// **'Done'**
  String get remindersCardDone;

  /// Button on a reminder card.
  ///
  /// In en, this message translates to:
  /// **'Add to my reminders'**
  String get remindersCardAdd;

  /// Button on a reminder card that hides its buttons.
  ///
  /// In en, this message translates to:
  /// **'No thanks'**
  String get remindersCardNoThanks;

  /// Label of a fireside question card for today, the + menu row, the sheet title, and the chat list preview.
  ///
  /// In en, this message translates to:
  /// **'Fireside question'**
  String get firesideTitle;

  /// Label of a fireside question card from an earlier day.
  ///
  /// In en, this message translates to:
  /// **'Fireside question · {date}'**
  String firesideCardTitle(String date);

  /// The daily fireside question formed from its two choices.
  ///
  /// In en, this message translates to:
  /// **'{first} or {second}?'**
  String firesideQuestion(String first, String second);

  /// Your own fireside answer when the other person has not answered yet.
  ///
  /// In en, this message translates to:
  /// **'You chose {choice}.'**
  String firesideMine(String choice);

  /// Card text when the other person answered and you have not.
  ///
  /// In en, this message translates to:
  /// **'{name} answered. And you?'**
  String firesideTheirs(String name);

  /// Card text when the other person answered and their name is not loaded yet.
  ///
  /// In en, this message translates to:
  /// **'Answered. And you?'**
  String get firesideTheirsUnnamed;

  /// Shown under both answers when both people picked the same choice.
  ///
  /// In en, this message translates to:
  /// **'You both chose {choice}!'**
  String firesideBothChose(String choice);

  /// Label for the other person when their name is not loaded yet.
  ///
  /// In en, this message translates to:
  /// **'The other person'**
  String get firesideThem;

  /// Your label in the fireside answer comparison.
  ///
  /// In en, this message translates to:
  /// **'You'**
  String get firesideYou;

  /// Shown instead of buttons when the chat takes no messages.
  ///
  /// In en, this message translates to:
  /// **'You can\'t answer in this chat any more.'**
  String get firesideCannotAnswer;

  /// Shown in the fireside sheet when today's question is already answered.
  ///
  /// In en, this message translates to:
  /// **'Tomorrow there is a new one.'**
  String get firesideTomorrow;

  /// Shown and spoken while reading today's fireside answers.
  ///
  /// In en, this message translates to:
  /// **'Loading today\'s question'**
  String get firesideLoading;

  /// Title of the question when closing a half-written new reminder.
  ///
  /// In en, this message translates to:
  /// **'Discard this reminder?'**
  String get remindersDiscardTitle;

  /// Body of the question when closing a half-written new reminder.
  ///
  /// In en, this message translates to:
  /// **'What you wrote is lost.'**
  String get remindersDiscardBody;

  /// Button that closes the new reminder sheet and drops what was written.
  ///
  /// In en, this message translates to:
  /// **'Discard'**
  String get remindersDiscardConfirm;

  /// Button that closes the question and returns to writing the reminder.
  ///
  /// In en, this message translates to:
  /// **'Keep writing'**
  String get remindersDiscardKeep;

  /// Name of the small daily puzzle; title of its page, tile and card.
  ///
  /// In en, this message translates to:
  /// **'Campfire'**
  String get campfireTitle;

  /// Shown while a puzzle is opened.
  ///
  /// In en, this message translates to:
  /// **'Loading the puzzle…'**
  String get campfireLoading;

  /// Title of the error page of a puzzle.
  ///
  /// In en, this message translates to:
  /// **'This puzzle didn\'t open'**
  String get campfireLoadFailed;

  /// The puzzle of today, without a word about how far it is.
  ///
  /// In en, this message translates to:
  /// **'Today\'s puzzle'**
  String get campfireToday;

  /// Marks a puzzle that is not a daily one.
  ///
  /// In en, this message translates to:
  /// **'Practice'**
  String get campfirePractice;

  /// Line above the board: which puzzle, and how many camps it has.
  ///
  /// In en, this message translates to:
  /// **'{puzzle} · {camps}'**
  String campfireInfo(String puzzle, String camps);

  /// How many camps a board has.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 camp} other{{count} camps}}'**
  String campfireCamps(int count);

  /// A time for screen readers, such as 1 minute 24 seconds.
  ///
  /// In en, this message translates to:
  /// **'{minutes, plural, =0{} =1{1 minute } other{{minutes} minutes }}{seconds, plural, =1{1 second} other{{seconds} seconds}}'**
  String campfireTimeSpoken(int minutes, int seconds);

  /// Screen reader label of the running timer.
  ///
  /// In en, this message translates to:
  /// **'Time: {time}'**
  String campfireTimer(String time);

  /// The rules in one line under the board.
  ///
  /// In en, this message translates to:
  /// **'One fire in each row, column and camp. Fires never touch.'**
  String get campfireRule;

  /// Shown when fires break this rule.
  ///
  /// In en, this message translates to:
  /// **'Two fires are in the same row.'**
  String get campfireWrongRow;

  /// Shown when fires break this rule.
  ///
  /// In en, this message translates to:
  /// **'Two fires are in the same column.'**
  String get campfireWrongColumn;

  /// Shown when fires break this rule.
  ///
  /// In en, this message translates to:
  /// **'Two fires are in the same camp.'**
  String get campfireWrongCamp;

  /// Shown when fires stand on neighbouring squares, also at a corner.
  ///
  /// In en, this message translates to:
  /// **'Two fires touch.'**
  String get campfireWrongTouch;

  /// What a hint did.
  ///
  /// In en, this message translates to:
  /// **'Hint: a fire goes in row {row}, column {column}.'**
  String campfireHintPlaced(int row, int column);

  /// What a hint did: it took the fire away.
  ///
  /// In en, this message translates to:
  /// **'Hint: the fire in row {row}, column {column} was wrong.'**
  String campfireHintRemoved(int row, int column);

  /// Shown when the phone could not keep the board.
  ///
  /// In en, this message translates to:
  /// **'Your last change isn\'t saved.'**
  String get campfireSaveFailed;

  /// Shown when a hint could not be given because of an error.
  ///
  /// In en, this message translates to:
  /// **'No hint this time.'**
  String get campfireHintFailed;

  /// Screen reader name of the board.
  ///
  /// In en, this message translates to:
  /// **'Board with {count} rows and {count} columns'**
  String campfireBoard(int count);

  /// Screen reader label of a square.
  ///
  /// In en, this message translates to:
  /// **'Row {row}, column {column}, camp {camp}'**
  String campfireCell(int row, int column, int camp);

  /// A square with nothing on it.
  ///
  /// In en, this message translates to:
  /// **'Empty'**
  String get campfireCellEmpty;

  /// A square marked with a cross.
  ///
  /// In en, this message translates to:
  /// **'Cross'**
  String get campfireCellMark;

  /// A square with a fire.
  ///
  /// In en, this message translates to:
  /// **'Fire'**
  String get campfireCellFire;

  /// A square with a fire that breaks a rule.
  ///
  /// In en, this message translates to:
  /// **'Fire, breaks a rule'**
  String get campfireCellWrong;

  /// Follows Double tap to… in a screen reader.
  ///
  /// In en, this message translates to:
  /// **'change it'**
  String get campfireCellTap;

  /// Follows Double tap and hold to… in a screen reader.
  ///
  /// In en, this message translates to:
  /// **'set a fire'**
  String get campfireCellHold;

  /// Takes the last change back.
  ///
  /// In en, this message translates to:
  /// **'Undo'**
  String get campfireUndo;

  /// Asks for help with the puzzle.
  ///
  /// In en, this message translates to:
  /// **'Hint'**
  String get campfireHint;

  /// Empties the board.
  ///
  /// In en, this message translates to:
  /// **'Clear'**
  String get campfireClear;

  /// Question before a board with several filled squares is emptied.
  ///
  /// In en, this message translates to:
  /// **'Clear the board?'**
  String get campfireClearTitle;

  /// Explains what Clear does.
  ///
  /// In en, this message translates to:
  /// **'Undo brings it back while the puzzle is open.'**
  String get campfireClearBody;

  /// Title of the rules, and the button that opens them.
  ///
  /// In en, this message translates to:
  /// **'How to play'**
  String get campfireHelp;

  /// First rule.
  ///
  /// In en, this message translates to:
  /// **'Put one fire in each row, each column and each camp. A camp is an area with a thick edge.'**
  String get campfireHelpGoal;

  /// Second rule.
  ///
  /// In en, this message translates to:
  /// **'Fires never touch, not even at a corner.'**
  String get campfireHelpTouch;

  /// How to use the board.
  ///
  /// In en, this message translates to:
  /// **'Tap a square for a cross, where no fire can be. Tap again for a fire. Hold it to set a fire at once.'**
  String get campfireHelpTap;

  /// What a hint does.
  ///
  /// In en, this message translates to:
  /// **'Stuck? A hint sets the next fire or takes a wrong one away.'**
  String get campfireHelpHint;

  /// Screen reader label of the picture in the rules.
  ///
  /// In en, this message translates to:
  /// **'Example: a board with four camps and one fire in each row, column and camp.'**
  String get campfireHelpExample;

  /// Closes the rules, and confirms guestRecovery.
  ///
  /// In en, this message translates to:
  /// **'Got it'**
  String get campfireHelpDone;

  /// Title when a puzzle is solved.
  ///
  /// In en, this message translates to:
  /// **'Solved!'**
  String get campfireSolved;

  /// How many hints were used.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =0{no hints} =1{1 hint} other{{count} hints}}'**
  String campfireHints(int count);

  /// On how many days of this week the daily puzzle was solved.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =0{No daily puzzle this week yet} =1{1 day this week} other{{count} days this week}}'**
  String campfireWeek(int count);

  /// Screen reader sentence for the seven dots: the number of days, then their names.
  ///
  /// In en, this message translates to:
  /// **'{week}: {days}'**
  String campfireWeekSpoken(String week, String days);

  /// Sends the solved puzzle to a chat.
  ///
  /// In en, this message translates to:
  /// **'Share in a chat'**
  String get campfireShare;

  /// Opens the choice of practice puzzles.
  ///
  /// In en, this message translates to:
  /// **'Play another one'**
  String get campfireAnother;

  /// Title of the choice of practice puzzles.
  ///
  /// In en, this message translates to:
  /// **'Practice puzzle'**
  String get campfirePracticeTitle;

  /// Practice puzzle with 6 camps.
  ///
  /// In en, this message translates to:
  /// **'Small'**
  String get campfireSmall;

  /// Practice puzzle with 7 camps.
  ///
  /// In en, this message translates to:
  /// **'Medium'**
  String get campfireMedium;

  /// Practice puzzle with 8 camps.
  ///
  /// In en, this message translates to:
  /// **'Large'**
  String get campfireLarge;

  /// Shown in the choice of a chat to share in.
  ///
  /// In en, this message translates to:
  /// **'Loading your chats…'**
  String get campfireChatsLoading;

  /// Shown when there is no chat to share in.
  ///
  /// In en, this message translates to:
  /// **'You have no chats yet.'**
  String get campfireChatsEmpty;

  /// Shown after a solved puzzle was sent to a chat.
  ///
  /// In en, this message translates to:
  /// **'Sent to {name}'**
  String campfireShared(String name);

  /// Tile on Chats: not started.
  ///
  /// In en, this message translates to:
  /// **'Today\'s puzzle is ready'**
  String get campfireTileReady;

  /// Tile on Chats: started, with the time so far.
  ///
  /// In en, this message translates to:
  /// **'Keep going, {time}'**
  String campfireTileGoing(String time);

  /// Tile on Chats: solved, with the time.
  ///
  /// In en, this message translates to:
  /// **'Solved in {time}'**
  String campfireTileSolved(String time);

  /// Title of a card in a chat: a date, or Practice.
  ///
  /// In en, this message translates to:
  /// **'Campfire · {puzzle}'**
  String campfireCardTitle(String puzzle);

  /// Your own card in a chat.
  ///
  /// In en, this message translates to:
  /// **'You solved it in {time}'**
  String campfireCardMine(String time);

  /// Card of somebody else while you have not solved it. Never says the time.
  ///
  /// In en, this message translates to:
  /// **'{name} solved it. Solve it too to compare.'**
  String campfireCardTheirs(String name);

  /// Card of somebody else after you solved it, above both times.
  ///
  /// In en, this message translates to:
  /// **'You both solved it'**
  String get campfireCardBoth;

  /// Your line in the comparison of times.
  ///
  /// In en, this message translates to:
  /// **'You'**
  String get campfireCardYou;

  /// A time and the number of hints.
  ///
  /// In en, this message translates to:
  /// **'{time} · {hints}'**
  String campfireCardResult(String time, String hints);

  /// Opens the puzzle of a card.
  ///
  /// In en, this message translates to:
  /// **'Play'**
  String get campfireCardPlay;

  /// Name of a night with no extra rule.
  ///
  /// In en, this message translates to:
  /// **'Clear night'**
  String get campfireNightClearTitle;

  /// Rule sentence in the strip for a clear night.
  ///
  /// In en, this message translates to:
  /// **'Nothing extra tonight.'**
  String get campfireNightClearBody;

  /// Name of a night with wet squares.
  ///
  /// In en, this message translates to:
  /// **'Rainy night'**
  String get campfireNightRainTitle;

  /// Rule sentence for a rainy night.
  ///
  /// In en, this message translates to:
  /// **'No fire burns on a wet square.'**
  String get campfireNightRainBody;

  /// Name of a night with diagonal wind.
  ///
  /// In en, this message translates to:
  /// **'Windy night'**
  String get campfireNightWindTitle;

  /// Rule sentence in the strip when wind blows from top left to bottom right.
  ///
  /// In en, this message translates to:
  /// **'No two fires on one line of the wind. It blows from top left to bottom right.'**
  String get campfireNightWindFalling;

  /// Rule sentence in the strip when wind blows from top right to bottom left.
  ///
  /// In en, this message translates to:
  /// **'No two fires on one line of the wind. It blows from top right to bottom left.'**
  String get campfireNightWindRising;

  /// Name of a night with smoking squares.
  ///
  /// In en, this message translates to:
  /// **'Smoky night'**
  String get campfireNightSmokeTitle;

  /// Rule sentence in the strip for a smoky night.
  ///
  /// In en, this message translates to:
  /// **'One fire next to each smoking square (corners count), none on it.'**
  String get campfireNightSmokeBody;

  /// Shown when a fire stands on a wet square.
  ///
  /// In en, this message translates to:
  /// **'A fire is on a wet square.'**
  String get campfireNightWrongWet;

  /// Shown when two fires share a line of the wind.
  ///
  /// In en, this message translates to:
  /// **'Two fires are on one line of the wind.'**
  String get campfireNightWrongWind;

  /// Shown when a fire stands on a smoking square.
  ///
  /// In en, this message translates to:
  /// **'A fire is on a smoking square.'**
  String get campfireNightWrongSmokeSquare;

  /// Shown when too many fires sit next to a smoking square.
  ///
  /// In en, this message translates to:
  /// **'More than one fire is next to a smoking square.'**
  String get campfireNightWrongSmoke;

  /// Shown once every row has a fire and a smoking square still has no fire next to it.
  ///
  /// In en, this message translates to:
  /// **'A smoking square has no fire next to it.'**
  String get campfireNightWrongSmokeMissing;

  /// Adds wet to a square's screen reader label.
  ///
  /// In en, this message translates to:
  /// **'{cell}, wet'**
  String campfireNightCellWet(String cell);

  /// Adds smoking to a square's screen reader label.
  ///
  /// In en, this message translates to:
  /// **'{cell}, smoking'**
  String campfireNightCellSmoking(String cell);

  /// Heading of the nights section in How to play.
  ///
  /// In en, this message translates to:
  /// **'Every day is another night'**
  String get campfireNightHelpTitle;

  /// Short rule for clear night in How to play.
  ///
  /// In en, this message translates to:
  /// **'Nothing extra.'**
  String get campfireNightHelpClear;

  /// Short rule for windy night in How to play.
  ///
  /// In en, this message translates to:
  /// **'No two fires on one line of the wind.'**
  String get campfireNightHelpWind;

  /// Short rule for smoky night in How to play.
  ///
  /// In en, this message translates to:
  /// **'Exactly one fire next to each smoking square (corners count), none on it.'**
  String get campfireNightHelpSmoke;

  /// Line under the week dots after solving today's puzzle.
  ///
  /// In en, this message translates to:
  /// **'Tomorrow is another night.'**
  String get campfireNightTomorrow;

  /// Choice of the + button in a chat: play the puzzle of the day.
  ///
  /// In en, this message translates to:
  /// **'Today\'s puzzle'**
  String get togetherPlayToday;

  /// Choice of the + button in a chat: send the solved puzzle of the day to this chat.
  ///
  /// In en, this message translates to:
  /// **'Share today\'s puzzle'**
  String get togetherShareToday;

  /// Title and entry for the saved messages page.
  ///
  /// In en, this message translates to:
  /// **'Saved messages'**
  String get savedMessagesTitle;

  /// Privacy note on saved messages.
  ///
  /// In en, this message translates to:
  /// **'Only on this phone. The other person doesn\'t see what you save.'**
  String get savedMessagesPrivacy;

  /// Sign out note on saved messages.
  ///
  /// In en, this message translates to:
  /// **'Signing out removes them.'**
  String get savedMessagesSignOut;

  /// Label of the saved message search field.
  ///
  /// In en, this message translates to:
  /// **'Search saved messages'**
  String get savedMessagesSearch;

  /// Filter for all people.
  ///
  /// In en, this message translates to:
  /// **'All'**
  String get savedMessagesAll;

  /// Loading label on saved messages.
  ///
  /// In en, this message translates to:
  /// **'Loading saved messages…'**
  String get savedMessagesLoading;

  /// Empty saved messages explanation.
  ///
  /// In en, this message translates to:
  /// **'Hold a message and tap Save to find it here.'**
  String get savedMessagesEmpty;

  /// Empty search result.
  ///
  /// In en, this message translates to:
  /// **'No saved messages found.'**
  String get savedMessagesNothingFound;

  /// Saved messages read error.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t load saved messages.'**
  String get savedMessagesError;

  /// Button to remove one saved message.
  ///
  /// In en, this message translates to:
  /// **'Remove from saved'**
  String get savedMessagesRemove;

  /// Confirmation after removing one saved message.
  ///
  /// In en, this message translates to:
  /// **'Removed from saved.'**
  String get savedMessagesRemoved;

  /// Undo removal of a saved message.
  ///
  /// In en, this message translates to:
  /// **'Undo'**
  String get savedMessagesUndo;

  /// Saved message action failed.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t change saved messages. Try again.'**
  String get savedMessagesActionError;

  /// Saved message limit.
  ///
  /// In en, this message translates to:
  /// **'You have 500 saved messages. Remove some to save more.'**
  String get savedMessagesFull;

  /// Fallback for a missing chat name.
  ///
  /// In en, this message translates to:
  /// **'Unknown person'**
  String get savedMessagesUnavailableName;

  /// Load unavailable saved entries.
  ///
  /// In en, this message translates to:
  /// **'Load'**
  String get savedMessagesLoad;

  /// Remove unavailable saved entries.
  ///
  /// In en, this message translates to:
  /// **'Remove'**
  String get savedMessagesRemoveAll;

  /// Confirmation title for removing unavailable entries.
  ///
  /// In en, this message translates to:
  /// **'Remove unavailable saved messages?'**
  String get savedMessagesRemoveTitle;

  /// Confirmation body for removing unavailable entries.
  ///
  /// In en, this message translates to:
  /// **'They won\'t be in your saved messages anymore.'**
  String get savedMessagesRemoveBody;

  /// Result when unavailable entries cannot be found.
  ///
  /// In en, this message translates to:
  /// **'Some saved messages are gone and can\'t be loaded.'**
  String get savedMessagesGone;

  /// Result when loading some unavailable entries fails.
  ///
  /// In en, this message translates to:
  /// **'Some saved messages couldn\'t be loaded. Try again.'**
  String get savedMessagesLoadError;

  /// Progress label while removing unavailable entries.
  ///
  /// In en, this message translates to:
  /// **'Removing saved messages…'**
  String get savedMessagesRemoving;

  /// Count of saved entries whose messages cannot be shown.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, one{1 saved message can\'t be shown right now} other{{count} saved messages can\'t be shown right now}}'**
  String savedMessagesUnavailable(int count);

  /// Progress loading unavailable saved entries.
  ///
  /// In en, this message translates to:
  /// **'Loading {done} of {total}…'**
  String savedMessagesProgress(int done, int total);

  /// Help text for saving a message.
  ///
  /// In en, this message translates to:
  /// **'Only you see it'**
  String get savedMessageOnlyYou;

  /// Confirmation that a message was saved.
  ///
  /// In en, this message translates to:
  /// **'Saved'**
  String get savedMessageSaved;

  /// Open saved messages from the save confirmation.
  ///
  /// In en, this message translates to:
  /// **'Open'**
  String get savedMessageOpen;

  /// Screen reader name for the bookmark beside a message time.
  ///
  /// In en, this message translates to:
  /// **'Saved message'**
  String get savedMessageBookmark;

  /// A saved message is unavailable on this phone.
  ///
  /// In en, this message translates to:
  /// **'This message isn\'t on this phone right now.'**
  String get savedMessageNotOnPhone;

  /// Opens today's puzzle without signing in: title of the card on Welcome, button on Sign in and on the page for a session that can't be restored.
  ///
  /// In en, this message translates to:
  /// **'Play without an account'**
  String get guestPlay;

  /// Second line of the card on Welcome, under guestPlay.
  ///
  /// In en, this message translates to:
  /// **'Today\'s puzzle and practice. Works offline.'**
  String get guestEntryBody;

  /// Row on the puzzle page while nobody is signed in. 'It' is the progress. The action beside it is actionSignIn.
  ///
  /// In en, this message translates to:
  /// **'Playing as a guest. Anyone who uses this phone can see it.'**
  String get guestInfo;

  /// Button on a solved puzzle where an account would share it in a chat.
  ///
  /// In en, this message translates to:
  /// **'Sign in to share'**
  String get guestSignInToShare;

  /// Name of the menu button on the puzzle page when it holds guest actions.
  ///
  /// In en, this message translates to:
  /// **'More options'**
  String get guestMenu;

  /// Menu entry, button on the error page and confirm button: removes all puzzles played without an account on this phone.
  ///
  /// In en, this message translates to:
  /// **'Clear guest progress'**
  String get guestClear;

  /// Title of the question before guest progress is removed.
  ///
  /// In en, this message translates to:
  /// **'Clear guest progress?'**
  String get guestClearTitle;

  /// Text of the question before guest progress is removed.
  ///
  /// In en, this message translates to:
  /// **'All puzzles played without an account on this phone are removed. Progress saved to an account stays.'**
  String get guestClearBody;

  /// Banner when removing guest progress failed, with a retry.
  ///
  /// In en, this message translates to:
  /// **'Guest progress couldn\'t be cleared.'**
  String get guestClearFailed;

  /// Banner after the damaged guest store was replaced by an empty one. It stays until the player confirms it with campfireHelpDone.
  ///
  /// In en, this message translates to:
  /// **'Earlier guest progress could not be read.'**
  String get guestRecovery;

  /// Title of the sheet that offers to copy guest progress into the account that just signed in.
  ///
  /// In en, this message translates to:
  /// **'Save guest progress to @{handle}?'**
  String guestSaveTitle(String handle);

  /// Explains what saving does and that neither copy comes back on a new phone.
  ///
  /// In en, this message translates to:
  /// **'You or someone else played on this phone without an account. Add it to this account, so it counts here. It stays on this phone and doesn\'t come back on a new one.'**
  String get guestSaveBody;

  /// Row in the save sheet: how many puzzles the guest solved.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 puzzle solved} other{{count} puzzles solved}}'**
  String guestSolvedCount(int count);

  /// Row in the save sheet: how many puzzles the guest started and did not solve.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 puzzle started} other{{count} puzzles started}}'**
  String guestStartedCount(int count);

  /// Warning in the save sheet: the progress can be another person's.
  ///
  /// In en, this message translates to:
  /// **'Shared phone? Only save what you played yourself.'**
  String get guestSharedPhone;

  /// Main button of the save sheet.
  ///
  /// In en, this message translates to:
  /// **'Save progress'**
  String get guestSave;

  /// Closes the save sheet without saving.
  ///
  /// In en, this message translates to:
  /// **'Not now'**
  String get guestNotNow;

  /// Under the buttons of the save sheet: where to find it again.
  ///
  /// In en, this message translates to:
  /// **'You can do this later in Campfire.'**
  String get guestSaveLater;

  /// Menu entry on the puzzle page of an account that opens the save sheet.
  ///
  /// In en, this message translates to:
  /// **'Save guest progress'**
  String get guestSaveMenu;

  /// Short message after the progress was copied into the account.
  ///
  /// In en, this message translates to:
  /// **'Guest progress saved.'**
  String get guestSaved;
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
