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
  String get signInTitle => 'Welcome back';

  @override
  String get fieldServerAddress => 'Server address';

  @override
  String get fieldEmail => 'Email';

  @override
  String get fieldPassword => 'Password';

  @override
  String get fieldNewPassword => 'New password';

  @override
  String get fieldChoosePassword => 'Choose your password';

  @override
  String get verifyPasswordNote =>
      'Choose the password you will use to sign in. This replaces any password entered before email verification.';

  @override
  String get verifyHandleNote =>
      'Your username is secured only after verification.';

  @override
  String get actionSignIn => 'Sign in';

  @override
  String get actionCreateAccount => 'Create account';

  @override
  String get actionVerifyEmailSetPassword => 'Verify email and set password';

  @override
  String get actionSetNewPassword => 'Set new password';

  @override
  String get actionIAlreadyHaveAccount => 'I already have an account';

  @override
  String get actionRetry => 'Retry';

  @override
  String get actionSignOut => 'Sign out';

  @override
  String get actionCancel => 'Cancel';

  @override
  String get actionResetLocalData => 'Reset local data on this device';

  @override
  String get resetLocalDataBody =>
      'Unsent messages and text, saved messages, reminders and this account\'s Campfire progress will be removed from this phone. Other messages are downloaded again from the server. If this device is full, free some space and try again first.';

  @override
  String get actionReset => 'Reset';

  @override
  String get validationHandleInvalid =>
      'Use 3-32 lower-case letters, numbers or underscores.';

  @override
  String get validationEmailInvalid =>
      'That doesn\'t look like an email address.';

  @override
  String get validationPasswordLength => 'Use at least 10 characters.';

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
      'You\'ll need your username and password to sign back in. Your chats stay on the server. Unsent text on this phone is removed.';

  @override
  String get connectionBanner => 'Connecting…';

  @override
  String get errorInvalidCredentials => 'Wrong username or password.';

  @override
  String errorHandleTaken(String handle) {
    return '@$handle is taken. Try another.';
  }

  @override
  String get errorInvalidCode =>
      'That code didn\'t work. Check it, or send a new one.';

  @override
  String get errorInvalidToken => 'That token is invalid or has expired.';

  @override
  String get errorDeviceLimit =>
      'You\'re signed in on 5 devices, the most Relay allows. Remove one from another phone (You → Devices), or reset your password to sign out everywhere.';

  @override
  String get errorRateLimited =>
      'Too many attempts. Wait a moment and try again.';

  @override
  String get errorNotFound => 'No user matches that username.';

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
  String get errorStorage => 'Your local data couldn\'t be opened. Try again.';

  @override
  String get errorUnexpected => 'Something went wrong. Try again.';

  @override
  String get errorUpdateRequired => 'Update required';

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
  String get settingsAccountSection => 'Account';

  @override
  String get deleteAccountTitle => 'Delete account';

  @override
  String get deleteAccountExplanation =>
      'You are signed out at once on all your devices. Your password, sessions, devices and their notification details are removed, and unsent text on all of them too.\n\nIn your chats, others see \"Message deleted\" from \"Deleted user\". The server keeps your sent messages hidden; they are not erased automatically. Messages already on another copy of the app can\'t be recalled.\n\nYour username and email can be used again for a new account.\n\nThis can\'t be undone.';

  @override
  String get deleteAccountWrongPassword => 'Wrong password.';

  @override
  String get deleteAccountUnavailable =>
      'This server doesn\'t offer account deletion.';

  @override
  String get deleteAccountUnknown =>
      'Relay couldn\'t confirm whether your account was deleted. You can try again.';

  @override
  String get deleteAccountNeedsPassword => 'Enter your password first.';

  @override
  String get settingsTitle => 'Settings';

  @override
  String get chatsEmptyBody =>
      'Start a chat with a friend\'s username. Messages can wait to send while you\'re offline.';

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
  String get uiMessageRemoved => 'Message deleted';

  @override
  String get uiNotSent => 'Not sent';

  @override
  String get uiDraft => 'Draft:';

  @override
  String uiPreviewDraft(String preview) {
    return 'Draft: $preview';
  }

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
  String get usernameCopyFailed => 'Couldn\'t copy username.';

  @override
  String get usernameCopied => 'Username copied.';

  @override
  String get connectionUpdating => 'Updating…';

  @override
  String get connectionOffline => 'Waiting for network…';

  @override
  String get connectionServerUpdateNeeded =>
      'This server needs an update to finish syncing. Ask its owner to update it.';

  @override
  String get connectionReplaced =>
      'This device connected elsewhere. Tap to reconnect.';

  @override
  String get connectionReconnect => 'Reconnect';

  @override
  String get connectionFailed => 'Can\'t connect – Retry';

  @override
  String get connectionRetry => 'Retry';

  @override
  String get newChatSearchHint => 'friend_username';

  @override
  String get newChatYourUsername => 'Your username';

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
  String get conversationHistoryUnavailable =>
      'Couldn\'t load the message history. Showing what\'s on this device.';

  @override
  String conversationEmptyTitle(String handle) {
    return 'Say hi to @$handle';
  }

  @override
  String get conversationEmptyBody =>
      'Write a message to start the conversation.';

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
  String get deletedUser => 'Deleted user';

  @override
  String get deletedCannotMessage => 'You can\'t message this user.';

  @override
  String chatInfoForName(String name) {
    return 'Chat info for $name';
  }

  @override
  String get moreChatOptions => 'More chat options';

  @override
  String get chatOptionsTitle => 'Chat options';

  @override
  String get chatInfoTitle => 'Chat info';

  @override
  String get chatInfoLoading => 'Loading chat info…';

  @override
  String get chatInfoLoadFailed => 'Couldn\'t load chat info.';

  @override
  String chatStartedOn(String date) {
    return 'Chat started on $date';
  }

  @override
  String get chatInfoUnknownTitle => 'Chat unavailable.';

  @override
  String get chatInfoUnknownBody =>
      'This chat isn\'t available on this device.';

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
  String get composerDraftUnreadable => 'Your unsent text could not be loaded.';

  @override
  String get composerDraftNotSaved =>
      'Not saved on this phone yet. If Relay closes now, this text is lost.';

  @override
  String get composerDraftTooLong =>
      'Too long to be kept. If Relay closes, this text is lost.';

  @override
  String get composerSendUnanswered =>
      'Relay can\'t tell yet whether this was sent.';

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
  String get youOfflineSaved => 'Offline · showing saved details';

  @override
  String get youUpdateFailedSaved => 'Couldn\'t update · showing saved details';

  @override
  String get licensesTitle => 'Open-source licenses';

  @override
  String get accountDeleted => 'Your account was deleted.';

  @override
  String get welcomeTitle => 'Pass it on.';

  @override
  String get welcomeBody => 'Private one-to-one chats.';

  @override
  String get updateRequiredBody =>
      'This version of Relay can\'t talk to the server any more. Install the latest version to keep chatting.';

  @override
  String welcomeServerChip(String host) {
    return 'Server: $host';
  }

  @override
  String get welcomeServerMissing => 'Set server';

  @override
  String get bannerDeviceSignedOut =>
      'This device was signed out. Sign in again to keep chatting.';

  @override
  String get serverSheetTitle => 'Server';

  @override
  String get serverSheetBody =>
      'Relay connects to the server you choose. Ask the person who runs your Relay server for its address.';

  @override
  String get serverSheetHint => 'https://relay.example.com';

  @override
  String get validationServerFormat =>
      'Enter an address like https://relay.example.com';

  @override
  String get validationServerHttps => 'Use an https:// address.';

  @override
  String get actionSave => 'Save';

  @override
  String get serverSessionStored => 'Sign out before changing servers.';

  @override
  String get serverSaved => 'Server saved.';

  @override
  String get actionServer => 'Server';

  @override
  String get fieldUsername => 'Username';

  @override
  String get actionNext => 'Next';

  @override
  String get signUpHandleTitle => 'Pick your username';

  @override
  String get signUpHandleBody =>
      'Friends find you by it. It can\'t be changed later.';

  @override
  String get signUpHandleHelper => '3–32 characters: letters, numbers and _';

  @override
  String get errorUsernameTaken => 'That username is taken. Try another.';

  @override
  String get errorVerifyHandleTaken =>
      'That username is taken. Choose another; your password will be set when verification succeeds.';

  @override
  String get signUpEmailTitle => 'What\'s your email?';

  @override
  String get signUpEmailBody =>
      'We\'ll send a 6-digit code to confirm it\'s you. Nobody else sees your email.';

  @override
  String get signUpPasswordTitle => 'Create a password';

  @override
  String get signUpPasswordBody =>
      'Use at least 10 characters. A short sentence works great.';

  @override
  String get passwordRuleLength => 'At least 10 characters';

  @override
  String get validationPasswordTooLong =>
      'That\'s too long. Use 128 characters or fewer.';

  @override
  String get errorCheckDetails =>
      'Something in your details isn\'t right. Check them and try again.';

  @override
  String get errorGeneric => 'Something went wrong on our side. Try again.';

  @override
  String get authCodeHelp =>
      'No code? Check your spam folder or request a new one.';

  @override
  String get authResetStepCode => 'Get a code by email';

  @override
  String get authResetStepPassword =>
      'Enter the code and choose a new password';

  @override
  String get codeTitle => 'Check your inbox';

  @override
  String codeBody(String maskedEmail) {
    return 'Enter the 6-digit code we sent to $maskedEmail.';
  }

  @override
  String get codeFieldLabel => '6-digit code';

  @override
  String get actionPaste => 'Paste';

  @override
  String get codePasteNone => 'No code found on the clipboard.';

  @override
  String get actionOpenEmail => 'Open email app';

  @override
  String codeResendIn(String time) {
    return 'Resend code in $time';
  }

  @override
  String get actionResendCode => 'Resend code';

  @override
  String get codeResent =>
      'If that email needs a code, a new one is on its way.';

  @override
  String get actionSendNewCode => 'Send a new code';

  @override
  String get actionStartOver => 'Wrong email? Start over';

  @override
  String get startOverTitle => 'Start over?';

  @override
  String get startOverBody =>
      'Your username is secured only after verification.';

  @override
  String get startOverConfirm => 'Start over';

  @override
  String get verifyLaterTitle => 'Verify later?';

  @override
  String get verifyLaterBody =>
      'You can enter a code and choose your sign-in password later from Sign in. Your username is secured only after verification.';

  @override
  String get verifyLaterConfirm => 'Verify later';

  @override
  String get verifyLaterCancel => 'Stay';

  @override
  String get verifiedTitle => 'You\'re verified.';

  @override
  String get signInBody => 'Sign in with your username.';

  @override
  String get actionForgotPassword => 'Forgot password?';

  @override
  String get signInCreateAccount => 'New here? Create account';

  @override
  String get signInEnterCode => 'Verify email';

  @override
  String get bannerVerifiedSignIn => 'Email verified. Sign in to continue.';

  @override
  String get bannerVerifiedChosenPassword =>
      'Email verified. Sign in with the password you just chose.';

  @override
  String get actionResetPassword => 'Reset password';

  @override
  String get verifyLaterScreenTitle => 'Verify your email';

  @override
  String get verifyLaterScreenBody =>
      'Enter the email you signed up with and the 6-digit code we sent.';

  @override
  String get actionSendMeCode => 'Send me a code';

  @override
  String get forgotTitle => 'Reset your password';

  @override
  String get forgotBody =>
      'Enter your account\'s email. We\'ll send a 6-digit code.';

  @override
  String get actionSendCode => 'Send code';

  @override
  String get resetTitle => 'Enter your code';

  @override
  String get resetAskBody =>
      'Enter your account\'s email and the 6-digit code.';

  @override
  String resetBody(String maskedEmail) {
    return 'If an account uses $maskedEmail, we\'ve sent it a 6-digit code.';
  }

  @override
  String get resetDoneTitle => 'Password updated';

  @override
  String get resetDoneBody =>
      'Password updated. If you haven\'t verified your email, enter a verification code and choose your sign-in password to finish.';

  @override
  String get restoreTitle => 'Couldn\'t reach your account';

  @override
  String get restoreSignOutTitle => 'Sign out of this device?';

  @override
  String get restoreSignOutBody =>
      'You\'ll need your username and password to sign back in. Unsent text on this phone is removed.';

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

  @override
  String get a11yInProgress => 'In progress';

  @override
  String get startupErrorTitle => 'Relay couldn\'t start';

  @override
  String get startupErrorBody =>
      'Something went wrong while opening the app. Try again, and if it keeps happening, reinstall the app.';

  @override
  String get startupErrorRetry => 'Try again';

  @override
  String get bannerCredentialsUnsaved =>
      'Your sign-in could not be saved on this device; you may need to sign in again next time.';

  @override
  String get bannerCredentialsNotCleared =>
      'Your previous sign-in could not be cleared from this device.';

  @override
  String get actionDismiss => 'Dismiss';

  @override
  String get bannerStorageRecovered =>
      'Local chat storage was repaired and your chats are syncing from the server.';

  @override
  String bannerStorageRecoveredLost(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other:
          'Local chat storage was rebuilt. $count unsent messages couldn\'t be recovered; an encrypted backup (.corrupt) was kept on this device.',
      one: 'Local chat storage was rebuilt. 1 unsent message couldn\'t be recovered; an encrypted backup (.corrupt) was kept on this device.',
    );
    return '$_temp0';
  }

  @override
  String get actionBlock => 'Block';

  @override
  String get actionUnblock => 'Unblock';

  @override
  String blockConfirmTitle(String handle) {
    return 'Block @$handle?';
  }

  @override
  String blockConfirmBody(String handle) {
    return 'You and @$handle can\'t message each other. The chat stays. They are not told.\n\nThey stop seeing new delivered and read marks from you.';
  }

  @override
  String chatBlockedBanner(String handle) {
    return 'You blocked @$handle';
  }

  @override
  String get contactChangePending => 'Waiting for confirmation';

  @override
  String get contactChangeUnconfirmed =>
      'Couldn\'t confirm. Check your connection and try again.';

  @override
  String blockFailed(String handle) {
    return 'Couldn\'t block @$handle. Try again.';
  }

  @override
  String unblockFailed(String handle) {
    return 'Couldn\'t unblock @$handle. Try again.';
  }

  @override
  String composerBlockedNotice(String handle, String notice) {
    return 'You blocked @$handle. $notice';
  }

  @override
  String get settingsPrivacySection => 'Privacy';

  @override
  String get blockedPeopleTitle => 'Blocked people';

  @override
  String get blockedPeopleLoading => 'Loading blocked people';

  @override
  String get blockedPeopleEmptyTitle => 'No blocked people';

  @override
  String get blockedPeopleEmptyBody =>
      'People you block can\'t message you, and you can\'t message them.';

  @override
  String get blockedPeopleLoadMore => 'Load more';

  @override
  String get blockedPeopleLoadingMore => 'Loading more';

  @override
  String get blockedPeopleHiddenName => 'Somebody from Memes';

  @override
  String get blockedPeopleHiddenUnblocked => 'Unblocked somebody from Memes.';

  @override
  String get blockedPeopleHiddenUnblockFailed =>
      'Couldn\'t unblock somebody from Memes. Try again.';

  @override
  String blockedPeopleUnblocked(String handle) {
    return 'Unblocked @$handle.';
  }

  @override
  String get chatReportHelp =>
      'Tell us what is wrong. It also blocks this person.';

  @override
  String get chatReportExplain =>
      'We get your reason and who is involved, not your messages. It also blocks this person: you can\'t write to each other. They are not told.';

  @override
  String get chatReportUnclear =>
      'We don\'t know if your report arrived. Check your connection and try again.';

  @override
  String get chatReportTooMany =>
      'You sent many reports in a short time. This one was not sent. Try again later.';

  @override
  String get chatReportChatGone =>
      'The server no longer knows this chat. Your report was not sent.';

  @override
  String get chatReportRefused => 'Your report was not sent. Try again.';

  @override
  String get chatReportBlocked =>
      'This person is blocked: you can\'t write to each other. They are not told.';

  @override
  String get chatReportNotBlocked =>
      'This person is not blocked: the account no longer exists or can\'t be blocked. They are not told.';

  @override
  String get chatReportBack => 'Back to Chats';

  @override
  String get actionClose => 'Close';

  @override
  String navigationTab(String label, int position, int total) {
    return '$label, tab $position of $total';
  }

  @override
  String navigationUnread(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Chats, $count unread messages',
      one: 'Chats, 1 unread message',
      zero: 'Chats',
    );
    return '$_temp0';
  }

  @override
  String get navigationChats => 'Chats';

  @override
  String get tasteTitle => 'Memes';

  @override
  String get tasteUnavailable =>
      'Memes is not open right now. Your chats work as always.';

  @override
  String get errorStale =>
      'This was changed in the meantime, maybe on another phone. Here is how it is now.';

  @override
  String get tasteLoading => 'Loading Memes';

  @override
  String get tasteUnavailableData =>
      'Your Memes data is still stored. You can delete it here.';

  @override
  String get tasteUnavailableIntroduction =>
      'You still have an open introduction. You can report that person here.';

  @override
  String get tasteRefused =>
      'This area is not available to you. Everything else in Relay stays the same.';

  @override
  String get tasteHeadline => 'Find people who laugh at the same things';

  @override
  String get tasteJoinStart => 'See how it works';

  @override
  String get tasteJoinTitle => 'Join Memes';

  @override
  String get tasteContinue => 'Continue';

  @override
  String get tasteConsentTitle => 'Before you start';

  @override
  String get tasteConsentIntro =>
      'Memes is for adults (18+). You sort memes, and Relay uses your answers to find people who laugh at the same things.';

  @override
  String get tasteConsentStoredTitle => 'What is stored:';

  @override
  String get tasteConsentStoredBody =>
      'the nickname, city, language and intent you enter, up to three humour tags, and your answer to each meme. Your messages are never read for this.';

  @override
  String get tasteConsentAgeTitle => 'Your age:';

  @override
  String get tasteConsentAgeBody =>
      'you enter your birth date on this phone. It is not sent or stored. Only \"18 or older: yes or no\" and the date of that answer are.';

  @override
  String get tasteConsentSeesTitle => 'Who sees it:';

  @override
  String get tasteConsentSeesBody =>
      'nobody sees your answers one by one. Someone you are introduced to sees your nickname and up to three memes you both liked. Your username is shown only if you both say yes.';

  @override
  String get tasteConsentTrialTitle => 'This is a test:';

  @override
  String get tasteConsentTrialBody =>
      'some introductions are made at random, to check whether matching by taste really works. You are not told which ones.';

  @override
  String get tasteConsentLeaveTitle => 'Pause or leave at any time:';

  @override
  String get tasteConsentLeaveBody =>
      'leaving hides you at once and deletes your Memes data. If someone has an open introduction to you, they keep the card with your nickname and shared memes until it closes, at most six days. Backups are overwritten after 35 days. Your normal chats stay.';

  @override
  String get tasteConsentAgree =>
      'I have read this and agree that Relay stores and uses my answers for Memes.';

  @override
  String get tasteConsentIntroductions => 'Introduce me to other people.';

  @override
  String get tasteConsentIntroductionsHelp =>
      'You can sort memes without this, and change it at any time.';

  @override
  String get tasteConsentMissing => 'Tick this box to go on.';

  @override
  String get tasteBirthTitle => 'When were you born?';

  @override
  String get tasteBirthLabel => 'Birth date';

  @override
  String get tasteBirthHelp =>
      'Day, month, year. The date stays on this phone.';

  @override
  String get tasteBirthInvalid => 'Enter a real date, for example 24 03 1990.';

  @override
  String get tasteBirthConfirmTitle => 'Is this date right?';

  @override
  String get tasteBirthConfirmBody =>
      'Check the birth date you entered. You can\'t change your answer later.';

  @override
  String get tasteBirthConfirm => 'It is right';

  @override
  String get tasteBirthChange => 'Change it';

  @override
  String get tasteAboutTitle => 'About you';

  @override
  String get tasteNickname => 'Nickname';

  @override
  String get tasteNicknameHelp => 'Only for Memes. Not your username.';

  @override
  String get tasteCity => 'City';

  @override
  String get tasteFieldRequired => 'Fill this in to go on.';

  @override
  String tasteFieldTooLong(int max) {
    return 'Use at most $max characters.';
  }

  @override
  String get tasteLookingFor => 'What are you looking for?';

  @override
  String get tasteIntentCasual => 'Casual talk';

  @override
  String get tasteIntentFriendship => 'Friendship';

  @override
  String get tasteIntentOpen => 'Open to anything';

  @override
  String get tasteHumour => 'Your humour, up to three';

  @override
  String get tasteTagDry => 'Dry';

  @override
  String get tasteTagAbsurd => 'Absurd';

  @override
  String get tasteTagWholesome => 'Wholesome';

  @override
  String get tasteTagDark => 'Dark';

  @override
  String get tasteTagPuns => 'Puns';

  @override
  String get tasteTagSarcastic => 'Sarcastic';

  @override
  String get tasteTagNiche => 'Niche';

  @override
  String get tasteJoinAction => 'Join';

  @override
  String get tasteDeckOpen => 'Sort memes';

  @override
  String tasteCardsLeft(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count cards left',
      one: '1 card left',
      zero: 'No cards left',
    );
    return '$_temp0';
  }

  @override
  String tasteProgressShort(int answered, int needed) {
    return '$answered of $needed';
  }

  @override
  String get tasteYours => 'Your taste';

  @override
  String get tasteIntroduction => 'Introduction';

  @override
  String get tasteSettings => 'Memes settings';

  @override
  String get tastePausedNote => 'You are paused. Nobody is introduced to you.';

  @override
  String get tasteLike => 'I like it';

  @override
  String get tasteNotForMe => 'Not for me';

  @override
  String get tasteSkip => 'Skip';

  @override
  String get tasteUndo => 'Undo';

  @override
  String get tasteHint =>
      'Right: I like it. Left: not for me. Skip if you can\'t decide.';

  @override
  String get tasteWhyLiked =>
      'You liked it. Add a word if you want, or just go on.';

  @override
  String get tasteToneSoMe => 'So me';

  @override
  String get tasteToneDark => 'Dark but funny';

  @override
  String get tasteToneSending => 'Sending this to a friend';

  @override
  String get tasteNotedPass => 'Not for you. Noted.';

  @override
  String get tasteNotedSkip => 'Skipped. That is not an answer.';

  @override
  String get tasteTakenBack => 'Taken back. Answer this card again.';

  @override
  String get tasteLastCard => 'That was the last card.';

  @override
  String get tasteShowSkipped => 'Show skipped memes again';

  @override
  String get tasteUnsaved => 'Your last answers are not saved yet.';

  @override
  String get tasteSendAgain => 'Not saved yet. Try again';

  @override
  String get tasteNoCards => 'There are no cards yet.';

  @override
  String get tasteSeeYours => 'See your taste';

  @override
  String tastePosition(int position, int total) {
    return 'Card $position of $total';
  }

  @override
  String tastePositionShort(int position, int total) {
    return '$position of $total';
  }

  @override
  String tasteReadPicture(String description) {
    return 'Picture: $description';
  }

  @override
  String get tastePictureError =>
      'This picture did not load. Try again, or skip it.';

  @override
  String get tastePictureRetry => 'Load the picture again';

  @override
  String tasteLiked(int liked, int total) {
    return 'You liked $liked of $total';
  }

  @override
  String tasteRest(int passed, int skipped) {
    return '$passed not for you, $skipped skipped';
  }

  @override
  String get tasteOnlyCounts =>
      'These are only counts, and only you see them. Relay does not guess who you are.';

  @override
  String get tasteWords => 'Your words';

  @override
  String get tasteLikedCards => 'Cards you liked';

  @override
  String get tasteTakeBack => 'Take back';

  @override
  String get tasteNoAnswers =>
      'Nothing to count yet. Swipe on a few cards first.';

  @override
  String get tasteBothLike => 'You both like';

  @override
  String tasteClosesAt(String date, String time) {
    return 'Open until $date, $time';
  }

  @override
  String get tasteInterested => 'Interested';

  @override
  String get tasteNotNow => 'Not now';

  @override
  String get tasteNotNowDone =>
      'Saved: not now. You can change it until this closes.';

  @override
  String get tasteWaitingTitle => 'Nobody right now';

  @override
  String get tasteWaitingBody =>
      'We look again in the next round. It can take a while, and we can\'t promise that we find somebody.';

  @override
  String get tasteSwitchedOffTitle => 'Introductions are off';

  @override
  String get tasteSwitchedOffBody =>
      'You can switch them on in the Memes settings.';

  @override
  String get tastePausedTitle => 'You are paused';

  @override
  String get tastePausedBody =>
      'Nobody is introduced to you until you resume in the Memes settings.';

  @override
  String get tasteNotEnoughTitle => 'A few more cards first';

  @override
  String tasteNotEnoughBody(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: 'Answer $count more cards, then we look for somebody.',
      one: 'Answer 1 more card, then we look for somebody.',
    );
    return '$_temp0';
  }

  @override
  String get tasteMatchTitle => 'You both said yes';

  @override
  String tasteMatchBody(String nickname) {
    return 'There is a chat with $nickname now. In it you see each other\'s username.';
  }

  @override
  String get tasteOpenChat => 'Open the chat';

  @override
  String get tasteReport => 'Report this person';

  @override
  String get tasteReportHelp =>
      'Is something wrong, such as an insulting nickname? Tell us. It also blocks this person.';

  @override
  String get tasteReportTitle => 'Why do you report this person?';

  @override
  String get tasteReportChoose => 'Choose a reason. Nothing is sent yet.';

  @override
  String get tasteReportConfirm => 'Report and block this person?';

  @override
  String get tasteReportBody =>
      'We look at your report. It also blocks this person: you can\'t write to each other or be introduced again. They are not told.';

  @override
  String get tasteReportAction => 'Report and block';

  @override
  String get tasteReportSentTitle => 'Report sent';

  @override
  String get tasteReportSentBody =>
      'This person is blocked: you can\'t write to each other or be introduced again. They are not told.';

  @override
  String get tasteBackToMemes => 'Back to Memes';

  @override
  String get tasteReportDone => 'Reported and blocked.';

  @override
  String get tasteReasonSpam => 'Spam or advertising';

  @override
  String get tasteReasonHarassment => 'Insults or harassment';

  @override
  String get tasteReasonUnderage => 'Seems to be under 18';

  @override
  String get tasteReasonSexual => 'Sexual content';

  @override
  String get tasteReasonThreat => 'Threats';

  @override
  String get tasteReasonOther => 'Something else';

  @override
  String get tasteProfileEdit => 'Your profile';

  @override
  String get tasteProfileSaved => 'Profile saved.';

  @override
  String get tastePause => 'Pause';

  @override
  String get tastePauseSubtitle =>
      'Nobody is introduced to you. Your data stays.';

  @override
  String get tasteResume => 'Resume';

  @override
  String get tasteLeave => 'Leave and delete my Memes data';

  @override
  String get tasteLeaveTitle => 'Leave and delete?';

  @override
  String get tasteLeaveBody =>
      'You are hidden at once, and your profile and answers are then deleted. This can\'t be undone. If someone has an open introduction to you, they keep its card until it closes, at most six days. Backups are overwritten after 35 days. Your chats and blocks stay.';

  @override
  String get tasteLeaveConfirm => 'Leave and delete';

  @override
  String get tasteLeft => 'You left Memes. Your data is being deleted.';

  @override
  String get tasteCalendar => 'Choose in the calendar';

  @override
  String get tasteNextPausedTitle => 'You are paused';

  @override
  String get tasteNextPausedBody =>
      'Nobody is introduced to you until you resume.';

  @override
  String get tasteNextSettings => 'Open Memes settings';

  @override
  String get tasteNextOffTitle => 'Introductions are off';

  @override
  String get tasteNextOffBody =>
      'You can sort memes, but you will not meet anybody until you switch introductions on.';

  @override
  String get tasteNextSwitch => 'Switch on in settings';

  @override
  String get tasteNextSortTitle => 'First, sort some memes';

  @override
  String tasteNextSortBody(int needed, int count) {
    return 'Like the ones that make you laugh. After $needed answers we can look for somebody with the same humour. You have $count.';
  }

  @override
  String get tasteNextWaitTitle => 'We are looking for somebody';

  @override
  String get tasteNextWaitBody =>
      'You don\'t have to do anything. When we find somebody who laughs at the same things, they appear here. It can take a while, and we can\'t promise it.';

  @override
  String get tasteNextNoTitle => 'You said: not now';

  @override
  String get tasteNextNoBody =>
      'You can change your answer until this introduction closes.';

  @override
  String get tasteIntroOffHelp =>
      'Off: you can sort memes, but you will not meet anybody.';

  @override
  String get tasteHowOne => 'Sort memes.';

  @override
  String get tasteHowTwo =>
      'We look for somebody who laughs at the same things.';

  @override
  String get tasteHowThree => 'You both say yes, and a chat opens.';

  @override
  String get tasteStepSort => 'Sort memes';

  @override
  String get tasteStepLook => 'We look';

  @override
  String get tasteStepMeet => 'Meet';

  @override
  String get tasteStepDone => 'done';

  @override
  String get tasteStepNow => 'now';

  @override
  String get tasteStepLater => 'still to come';

  @override
  String get tasteHowOneHelp => 'Say which ones make you laugh.';

  @override
  String get tasteHowTwoHelp =>
      'It can take a while, and we can\'t promise it.';

  @override
  String get tasteHowThreeHelp =>
      'Until then they only see your nickname and memes you both like.';

  @override
  String get tasteMoreHelps => 'More answers make it easier to find somebody.';

  @override
  String get tasteYoursHelp => 'Your counts. Only you see them.';

  @override
  String get tasteProgressDone => 'You have enough answers. Go on if you like.';

  @override
  String get tasteLastCardNext =>
      'When we find somebody, you see them in Memes.';

  @override
  String tasteReportReason(String reason) {
    return 'Reason: $reason';
  }

  @override
  String get tasteReportSentNext => 'We look at your report.';

  @override
  String get tasteReportSentUnblock =>
      'To unblock, open You > Settings > Blocked people.';

  @override
  String get tasteReportSentDanger =>
      'In danger? Call your local emergency number.';

  @override
  String tasteProfileSummary(String nickname, String city) {
    return '$nickname, $city';
  }

  @override
  String get tasteLeaveHelp => 'Hides you at once. This can\'t be undone.';

  @override
  String get tasteProgressFull => 'You have enough answers.';

  @override
  String tasteTakeBackOf(String description) {
    return 'Take back: $description';
  }

  @override
  String get tasteEnlarge => 'Show it larger';

  @override
  String get tasteFoundNew => 'New';

  @override
  String get tasteFoundTitle => 'We found somebody';

  @override
  String get tasteFoundBoth => 'You both like these:';

  @override
  String tasteMeet(String nickname) {
    return 'Meet $nickname';
  }

  @override
  String get tasteSortMore => 'Sort more memes';

  @override
  String get tasteWhileYouWait => 'While you wait';

  @override
  String tasteSaidYes(String nickname) {
    return 'You said yes to $nickname';
  }

  @override
  String tasteSaidYesBody(String nickname) {
    return 'If $nickname says yes too, a chat opens here. They only find out if you both say yes.';
  }

  @override
  String tasteSeeAgain(String nickname) {
    return 'See $nickname again';
  }

  @override
  String tasteBothYes(String nickname) {
    return 'You and $nickname both said yes';
  }

  @override
  String get tasteBothYesBody =>
      'Say hello. In the chat you see each other\'s username.';

  @override
  String get tasteSee => 'See';

  @override
  String get tasteIntroBefore =>
      'If you both say yes, a chat opens. They only find out if you both say yes.';

  @override
  String get tasteIntroYesTitle => 'You said yes';

  @override
  String tasteIntroYesBody(String nickname) {
    return 'If $nickname says yes too, a chat opens.';
  }

  @override
  String get tasteIntroChange => 'You can change your answer until it closes.';

  @override
  String tasteProgressRemaining(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count more, then we look for somebody',
      one: '1 more, then we look for somebody',
    );
    return '$_temp0';
  }

  @override
  String get tasteAfter20Title => 'Done. Now we look for somebody';

  @override
  String get tasteAfter20DoneTitle => 'Done sorting';

  @override
  String get tasteAfter20OffBody =>
      'Introductions are off. You can switch them on in the Memes settings.';

  @override
  String get tasteAfter20NextTitle => 'What happens next';

  @override
  String get tasteAfter20StepOne =>
      'We look for somebody who laughs at the same things. It can take a while, and we can\'t promise it.';

  @override
  String get tasteAfter20StepTwo =>
      'You see them here in Memes, with the memes you both like.';

  @override
  String get tasteAfter20StepThree => 'If you both say yes, a chat opens.';

  @override
  String get lookTitle => 'Look';

  @override
  String get lookDescription =>
      'Choose how Relay looks on this phone. You can change it at any time.';

  @override
  String get lookFresh => 'Fresh';

  @override
  String get lookSunset => 'Sunset';

  @override
  String get lookPop => 'Pop';

  @override
  String get lookSavedLocally => 'Saved on this phone only.';

  @override
  String get lookSaveFailed =>
      'Couldn\'t save your choice on this phone. It applies until Relay closes.';

  @override
  String get lookTryAgain => 'Try again';

  @override
  String get chatAdd => 'Add';

  @override
  String get chatRemindMe => 'Remind me';

  @override
  String chatCardReminder(String text) {
    return 'Reminder: $text';
  }

  @override
  String chatCardReminderDone(String text) {
    return 'Done: $text';
  }

  @override
  String get chatCardPuzzle => 'Campfire puzzle solved';

  @override
  String get remindersTitle => 'Reminders';

  @override
  String get remindersLoading => 'Loading your reminders';

  @override
  String get remindersNowHeader => 'Now';

  @override
  String get remindersComingUpHeader => 'Coming up';

  @override
  String get remindersDoneHeader => 'Done';

  @override
  String remindersDoneCount(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count done',
      one: '1 done',
    );
    return '$_temp0';
  }

  @override
  String get remindersEmptyTitle => 'Nothing planned';

  @override
  String get remindersEmptyBody =>
      'Write down what you don\'t want to forget, and Relay alerts you when it\'s time. In a chat you can also set a reminder for both of you.';

  @override
  String get remindersNew => 'New reminder';

  @override
  String get remindersLateNote =>
      'Alerts can come some minutes late. Don\'t use them for medicine or other urgent things.';

  @override
  String get remindersActionDone => 'Done';

  @override
  String get remindersActionLater => 'Later';

  @override
  String get remindersLaterTitle => 'Remind me later';

  @override
  String get remindersActionChangeTime => 'Change time';

  @override
  String get remindersActionOpenChat => 'Open the chat';

  @override
  String get remindersActionDelete => 'Delete';

  @override
  String get remindersOptionsTitle => 'Reminder';

  @override
  String get remindersOptionsHint => 'Shows what you can do';

  @override
  String get remindersDeleteTitle => 'Delete this reminder?';

  @override
  String get remindersDeleteBody => 'You can\'t undo this.';

  @override
  String get remindersDeleteSharedBody =>
      'It\'s only taken off your own list. You can\'t undo this.';

  @override
  String get remindersDeleted => 'Reminder deleted';

  @override
  String remindersMoved(String when) {
    return 'New time: $when';
  }

  @override
  String remindersSetFor(String when) {
    return 'Reminder set: $when';
  }

  @override
  String remindersMarkedDone(String text) {
    return 'Done: $text';
  }

  @override
  String get remindersOnlyYou => 'only you';

  @override
  String remindersWithPerson(String name) {
    return 'with $name';
  }

  @override
  String get remindersFromAlert => 'From your alert';

  @override
  String remindersDoneAt(String when) {
    return 'Done: $when';
  }

  @override
  String get remindersTomorrow => 'Tomorrow';

  @override
  String remindersWhenAround(String day, String time) {
    return '$day, around $time';
  }

  @override
  String remindersWhenPast(String day, String time) {
    return '$day, $time';
  }

  @override
  String get remindersInOneHour => 'In 1 hour';

  @override
  String get remindersThisEvening => 'This evening';

  @override
  String remindersTonight(String time) {
    return 'Tonight $time';
  }

  @override
  String get remindersTomorrowMorning => 'Tomorrow morning';

  @override
  String get remindersPickTime => 'Pick a time';

  @override
  String get remindersTextLabel => 'What should we remember?';

  @override
  String get remindersWhenLabel => 'When';

  @override
  String get remindersForLabel => 'For';

  @override
  String get remindersOnlyMe => 'Only me';

  @override
  String get remindersBothOfUs => 'Both of us';

  @override
  String get remindersOnlyMeNote => 'Only you see it.';

  @override
  String remindersBothNote(String name) {
    return '$name gets a card in this chat and can add it.';
  }

  @override
  String get remindersActionSet => 'Set reminder';

  @override
  String get remindersErrorNoTime => 'Choose a time.';

  @override
  String get remindersErrorNoText => 'Write what you want to remember.';

  @override
  String remindersErrorTextTooLong(int limit) {
    return 'That\'s too long. Use at most $limit characters.';
  }

  @override
  String get remindersErrorTimePast =>
      'That time has passed. Choose a later one.';

  @override
  String remindersErrorFull(int limit) {
    return 'You have $limit open reminders. Finish or delete one first.';
  }

  @override
  String get remindersErrorCannotShare =>
      'You can\'t send a card to this chat. Set it only for you.';

  @override
  String get remindersErrorOther => 'That didn\'t work. Try again.';

  @override
  String get remindersAlertsTitle => 'Let Relay alert you?';

  @override
  String get remindersAlertsBody =>
      'Relay needs your permission to alert you when it\'s time.';

  @override
  String get remindersAlertsContinue => 'Continue';

  @override
  String get remindersAlertsNotNow => 'Not now';

  @override
  String get remindersAlertsOff =>
      'Relay can\'t alert you. The list still works.';

  @override
  String get remindersAlertsTurnOn => 'Turn on';

  @override
  String get remindersAlertsSettings => 'Open settings';

  @override
  String remindersTileDue(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count are due',
      one: '1 is due',
    );
    return '$_temp0';
  }

  @override
  String remindersTileAround(String time) {
    return 'around $time';
  }

  @override
  String remindersTileNext(String text, String when) {
    return '$text · $when';
  }

  @override
  String get remindersTileError => 'Open to try again';

  @override
  String remindersCardFrom(String name) {
    return 'Reminder from $name';
  }

  @override
  String get remindersCardYours => 'Your reminder';

  @override
  String get remindersCardForBoth => 'For both of you.';

  @override
  String remindersCardSent(String name) {
    return 'For both of you. $name can add it.';
  }

  @override
  String get remindersCardMine => 'It\'s on your list.';

  @override
  String get remindersCardRefused => 'Not added. Nobody is told.';

  @override
  String get remindersCardPassed => 'This time has passed.';

  @override
  String get remindersCardDone => 'Done';

  @override
  String get remindersCardAdd => 'Add to my reminders';

  @override
  String get remindersCardNoThanks => 'No thanks';

  @override
  String get firesideTitle => 'Fireside question';

  @override
  String firesideCardTitle(String date) {
    return 'Fireside question · $date';
  }

  @override
  String firesideQuestion(String first, String second) {
    return '$first or $second?';
  }

  @override
  String firesideMine(String choice) {
    return 'You chose $choice.';
  }

  @override
  String firesideTheirs(String name) {
    return '$name answered. And you?';
  }

  @override
  String get firesideTheirsUnnamed => 'Answered. And you?';

  @override
  String firesideBothChose(String choice) {
    return 'You both chose $choice!';
  }

  @override
  String get firesideThem => 'The other person';

  @override
  String get firesideYou => 'You';

  @override
  String get firesideCannotAnswer => 'You can\'t answer in this chat any more.';

  @override
  String get firesideTomorrow => 'Tomorrow there is a new one.';

  @override
  String get firesideLoading => 'Loading today\'s question';

  @override
  String get remindersDiscardTitle => 'Discard this reminder?';

  @override
  String get remindersDiscardBody => 'What you wrote is lost.';

  @override
  String get remindersDiscardConfirm => 'Discard';

  @override
  String get remindersDiscardKeep => 'Keep writing';

  @override
  String get campfireTitle => 'Campfire';

  @override
  String get campfireLoading => 'Loading the puzzle…';

  @override
  String get campfireLoadFailed => 'This puzzle didn\'t open';

  @override
  String get campfireToday => 'Today\'s puzzle';

  @override
  String get campfirePractice => 'Practice';

  @override
  String campfireInfo(String puzzle, String camps) {
    return '$puzzle · $camps';
  }

  @override
  String campfireCamps(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count camps',
      one: '1 camp',
    );
    return '$_temp0';
  }

  @override
  String campfireTimeSpoken(int minutes, int seconds) {
    String _temp0 = intl.Intl.pluralLogic(
      minutes,
      locale: localeName,
      other: '$minutes minutes ',
      one: '1 minute ',
      zero: '',
    );
    String _temp1 = intl.Intl.pluralLogic(
      seconds,
      locale: localeName,
      other: '$seconds seconds',
      one: '1 second',
    );
    return '$_temp0$_temp1';
  }

  @override
  String campfireTimer(String time) {
    return 'Time: $time';
  }

  @override
  String get campfireRule =>
      'One fire in each row, column and camp. Fires never touch.';

  @override
  String get campfireWrongRow => 'Two fires are in the same row.';

  @override
  String get campfireWrongColumn => 'Two fires are in the same column.';

  @override
  String get campfireWrongCamp => 'Two fires are in the same camp.';

  @override
  String get campfireWrongTouch => 'Two fires touch.';

  @override
  String campfireHintPlaced(int row, int column) {
    return 'Hint: a fire goes in row $row, column $column.';
  }

  @override
  String campfireHintRemoved(int row, int column) {
    return 'Hint: the fire in row $row, column $column was wrong.';
  }

  @override
  String get campfireSaveFailed => 'Your last change isn\'t saved.';

  @override
  String get campfireHintFailed => 'No hint this time.';

  @override
  String campfireBoard(int count) {
    return 'Board with $count rows and $count columns';
  }

  @override
  String campfireCell(int row, int column, int camp) {
    return 'Row $row, column $column, camp $camp';
  }

  @override
  String get campfireCellEmpty => 'Empty';

  @override
  String get campfireCellMark => 'Cross';

  @override
  String get campfireCellFire => 'Fire';

  @override
  String get campfireCellWrong => 'Fire, breaks a rule';

  @override
  String get campfireCellTap => 'change it';

  @override
  String get campfireCellHold => 'set a fire';

  @override
  String get campfireUndo => 'Undo';

  @override
  String get campfireHint => 'Hint';

  @override
  String get campfireClear => 'Clear';

  @override
  String get campfireClearTitle => 'Clear the board?';

  @override
  String get campfireClearBody =>
      'Undo brings it back while the puzzle is open.';

  @override
  String get campfireHelp => 'How to play';

  @override
  String get campfireHelpGoal =>
      'Put one fire in each row, each column and each camp. A camp is an area with a thick edge.';

  @override
  String get campfireHelpTouch => 'Fires never touch, not even at a corner.';

  @override
  String get campfireHelpTap =>
      'Tap a square for a cross, where no fire can be. Tap again for a fire. Hold it to set a fire at once.';

  @override
  String get campfireHelpHint =>
      'Stuck? A hint sets the next fire or takes a wrong one away.';

  @override
  String get campfireHelpExample =>
      'Example: a board with four camps and one fire in each row, column and camp.';

  @override
  String get campfireHelpDone => 'Got it';

  @override
  String get campfireSolved => 'Solved!';

  @override
  String campfireHints(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count hints',
      one: '1 hint',
      zero: 'no hints',
    );
    return '$_temp0';
  }

  @override
  String campfireWeek(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count days this week',
      one: '1 day this week',
      zero: 'No daily puzzle this week yet',
    );
    return '$_temp0';
  }

  @override
  String campfireWeekSpoken(String week, String days) {
    return '$week: $days';
  }

  @override
  String get campfireShare => 'Share in a chat';

  @override
  String get campfireAnother => 'Play another one';

  @override
  String get campfirePracticeTitle => 'Practice puzzle';

  @override
  String get campfireSmall => 'Small';

  @override
  String get campfireMedium => 'Medium';

  @override
  String get campfireLarge => 'Large';

  @override
  String get campfireChatsLoading => 'Loading your chats…';

  @override
  String get campfireChatsEmpty => 'You have no chats yet.';

  @override
  String campfireShared(String name) {
    return 'Sent to $name';
  }

  @override
  String get campfireTileReady => 'Today\'s puzzle is ready';

  @override
  String campfireTileGoing(String time) {
    return 'Keep going, $time';
  }

  @override
  String campfireTileSolved(String time) {
    return 'Solved in $time';
  }

  @override
  String campfireCardTitle(String puzzle) {
    return 'Campfire · $puzzle';
  }

  @override
  String campfireCardMine(String time) {
    return 'You solved it in $time';
  }

  @override
  String campfireCardTheirs(String name) {
    return '$name solved it. Solve it too to compare.';
  }

  @override
  String get campfireCardBoth => 'You both solved it';

  @override
  String get campfireCardYou => 'You';

  @override
  String campfireCardResult(String time, String hints) {
    return '$time · $hints';
  }

  @override
  String get campfireCardPlay => 'Play';

  @override
  String get campfireNightClearTitle => 'Clear night';

  @override
  String get campfireNightClearBody => 'Nothing extra tonight.';

  @override
  String get campfireNightRainTitle => 'Rainy night';

  @override
  String get campfireNightRainBody => 'No fire burns on a wet square.';

  @override
  String get campfireNightWindTitle => 'Windy night';

  @override
  String get campfireNightWindFalling =>
      'No two fires on one line of the wind. It blows from top left to bottom right.';

  @override
  String get campfireNightWindRising =>
      'No two fires on one line of the wind. It blows from top right to bottom left.';

  @override
  String get campfireNightSmokeTitle => 'Smoky night';

  @override
  String get campfireNightSmokeBody =>
      'One fire next to each smoking square (corners count), none on it.';

  @override
  String get campfireNightWrongWet => 'A fire is on a wet square.';

  @override
  String get campfireNightWrongWind => 'Two fires are on one line of the wind.';

  @override
  String get campfireNightWrongSmokeSquare => 'A fire is on a smoking square.';

  @override
  String get campfireNightWrongSmoke =>
      'More than one fire is next to a smoking square.';

  @override
  String get campfireNightWrongSmokeMissing =>
      'A smoking square has no fire next to it.';

  @override
  String campfireNightCellWet(String cell) {
    return '$cell, wet';
  }

  @override
  String campfireNightCellSmoking(String cell) {
    return '$cell, smoking';
  }

  @override
  String get campfireNightHelpTitle => 'Every day is another night';

  @override
  String get campfireNightHelpClear => 'Nothing extra.';

  @override
  String get campfireNightHelpWind => 'No two fires on one line of the wind.';

  @override
  String get campfireNightHelpSmoke =>
      'Exactly one fire next to each smoking square (corners count), none on it.';

  @override
  String get campfireNightTomorrow => 'Tomorrow is another night.';

  @override
  String get togetherPlayToday => 'Today\'s puzzle';

  @override
  String get togetherShareToday => 'Share today\'s puzzle';

  @override
  String get savedMessagesTitle => 'Saved messages';

  @override
  String get savedMessagesPrivacy =>
      'Only on this phone. The other person doesn\'t see what you save.';

  @override
  String get savedMessagesSignOut => 'Signing out removes them.';

  @override
  String get savedMessagesSearch => 'Search saved messages';

  @override
  String get savedMessagesAll => 'All';

  @override
  String get savedMessagesLoading => 'Loading saved messages…';

  @override
  String get savedMessagesEmpty =>
      'Hold a message and tap Save to find it here.';

  @override
  String get savedMessagesNothingFound => 'No saved messages found.';

  @override
  String get savedMessagesError => 'Couldn\'t load saved messages.';

  @override
  String get savedMessagesRemove => 'Remove from saved';

  @override
  String get savedMessagesRemoved => 'Removed from saved.';

  @override
  String get savedMessagesUndo => 'Undo';

  @override
  String get savedMessagesActionError =>
      'Couldn\'t change saved messages. Try again.';

  @override
  String get savedMessagesFull =>
      'You have 500 saved messages. Remove some to save more.';

  @override
  String get savedMessagesUnavailableName => 'Unknown person';

  @override
  String get savedMessagesLoad => 'Load';

  @override
  String get savedMessagesRemoveAll => 'Remove';

  @override
  String get savedMessagesRemoveTitle => 'Remove unavailable saved messages?';

  @override
  String get savedMessagesRemoveBody =>
      'They won\'t be in your saved messages anymore.';

  @override
  String get savedMessagesGone =>
      'Some saved messages are gone and can\'t be loaded.';

  @override
  String get savedMessagesLoadError =>
      'Some saved messages couldn\'t be loaded. Try again.';

  @override
  String get savedMessagesRemoving => 'Removing saved messages…';

  @override
  String savedMessagesUnavailable(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count saved messages can\'t be shown right now',
      one: '1 saved message can\'t be shown right now',
    );
    return '$_temp0';
  }

  @override
  String savedMessagesProgress(int done, int total) {
    return 'Loading $done of $total…';
  }

  @override
  String get savedMessageOnlyYou => 'Only you see it';

  @override
  String get savedMessageSaved => 'Saved';

  @override
  String get savedMessageOpen => 'Open';

  @override
  String get savedMessageBookmark => 'Saved message';

  @override
  String get savedMessageNotOnPhone =>
      'This message isn\'t on this phone right now.';

  @override
  String get guestPlay => 'Play without an account';

  @override
  String get guestEntryBody => 'Today\'s puzzle and practice. Works offline.';

  @override
  String get guestInfo =>
      'Playing as a guest. Anyone who uses this phone can see it.';

  @override
  String get guestSignInToShare => 'Sign in to share';

  @override
  String get guestMenu => 'More options';

  @override
  String get guestClear => 'Clear guest progress';

  @override
  String get guestClearTitle => 'Clear guest progress?';

  @override
  String get guestClearBody =>
      'All puzzles played without an account on this phone are removed. Progress saved to an account stays.';

  @override
  String get guestClearFailed => 'Guest progress couldn\'t be cleared.';

  @override
  String get guestRecovery => 'Earlier guest progress could not be read.';

  @override
  String guestSaveTitle(String handle) {
    return 'Save guest progress to @$handle?';
  }

  @override
  String get guestSaveBody =>
      'You or someone else played on this phone without an account. Add it to this account, so it counts here. It stays on this phone and doesn\'t come back on a new one.';

  @override
  String guestSolvedCount(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count puzzles solved',
      one: '1 puzzle solved',
    );
    return '$_temp0';
  }

  @override
  String guestStartedCount(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count puzzles started',
      one: '1 puzzle started',
    );
    return '$_temp0';
  }

  @override
  String get guestSharedPhone =>
      'Shared phone? Only save what you played yourself.';

  @override
  String get guestSave => 'Save progress';

  @override
  String get guestNotNow => 'Not now';

  @override
  String get guestSaveLater => 'You can do this later in Campfire.';

  @override
  String get guestSaveMenu => 'Save guest progress';

  @override
  String get guestSaved => 'Guest progress saved.';
}
