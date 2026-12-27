import 'package:relay/bridge/generated/api/account.dart';
import 'package:relay/bridge/generated/api/chat.dart';
import 'package:relay/bridge/generated/api/draft.dart';
import 'package:relay/bridge/generated/frb_generated.dart';

class FakeRustLibApi implements RustLibApi {
  Future<void> Function({
    required String handle,
    required String email,
    required String password,
  })?
  onRegister;
  Future<void> Function({
    required String email,
    required String code,
    required String newPassword,
    String? handle,
  })?
  onVerifyEmail;
  Future<void> Function({required String email})? onResendVerification;
  Future<Me> Function()? onMe;
  Future<Me?> Function()? onMeCached;
  Future<StoredSession> Function({
    required String handle,
    required String password,
  })?
  onLogin;
  Future<StoredSession> Function({required StoredSession stored})? onRestore;
  Future<void> Function({required String email})? onForgotPassword;
  Future<void> Function({
    required String email,
    required String code,
    required String newPassword,
  })?
  onResetPassword;
  Future<void> Function({required String sessionId})? onLogout;
  Future<AccountDeletionResult> Function({required String password})?
  onDeleteAccount;
  Future<Identity> Function()? onWhoami;
  Future<List<Device>> Function()? onListDevices;
  Future<void> Function({required String id})? onRevokeDevice;
  Future<User> Function({required String handle})? onLookup;
  Future<ChatOpenOutcome> Function()? onChatOpenOutcome;
  Future<void> Function({required String dataDir, required List<int> dbKey})?
  onChatConfigure;
  Future<void> Function({
    required String userId,
    String? conversationId,
    required bool blocked,
  })?
  onChatSetBlocked;
  Future<ChatReportResult> Function({
    required String conversationId,
    required ChatReportReason reason,
  })?
  onChatReport;
  Future<BlockedPeoplePage> Function({String? cursor})? onChatBlockedPeople;
  Future<BlockedPeoplePageV2> Function({String? cursor})? onChatBlockedPeopleV2;
  Future<OpenedDraft> Function({required String conversationId})? onDraftOpen;
  Future<DraftSaveResult> Function({
    required String conversationId,
    required BigInt ticket,
    required String text,
    required bool leaving,
  })?
  onDraftSave;
  Future<DraftSendResult> Function({
    required String conversationId,
    required BigInt ticket,
    required String sendId,
    required String text,
  })?
  onDraftSend;

  @override
  Future<AccountDeletionResult> crateApiAccountAccountDelete({
    required String password,
  }) => onDeleteAccount!(password: password);

  @override
  Future<void> crateApiAccountAccountForgotPassword({required String email}) =>
      onForgotPassword!(email: email);

  @override
  Future<List<Device>> crateApiAccountAccountListDevices() => onListDevices!();

  @override
  Future<StoredSession> crateApiAccountAccountLogin({
    required String handle,
    required String password,
  }) => onLogin!(handle: handle, password: password);

  @override
  Future<void> crateApiAccountAccountLogout({required String sessionId}) =>
      onLogout!(sessionId: sessionId);

  @override
  Future<User> crateApiAccountAccountLookup({required String handle}) =>
      onLookup!(handle: handle);

  @override
  Future<void> crateApiAccountAccountRegister({
    required String handle,
    required String email,
    required String password,
  }) => onRegister!(handle: handle, email: email, password: password);

  @override
  Future<void> crateApiAccountAccountResetPassword({
    required String email,
    required String code,
    required String newPassword,
  }) => onResetPassword!(email: email, code: code, newPassword: newPassword);

  @override
  Future<StoredSession> crateApiAccountAccountRestore({
    required StoredSession stored,
  }) => onRestore!(stored: stored);

  @override
  Future<void> crateApiAccountAccountRevokeDevice({required String id}) =>
      onRevokeDevice!(id: id);

  @override
  Future<void> crateApiAccountAccountVerifyEmail({
    required String email,
    required String code,
    required String newPassword,
    String? handle,
  }) => onVerifyEmail!(
    email: email,
    code: code,
    newPassword: newPassword,
    handle: handle,
  );

  @override
  Future<void> crateApiAccountAccountResendVerification({
    required String email,
  }) => onResendVerification!(email: email);

  @override
  Future<Me> crateApiAccountAccountMe() => onMe!();

  @override
  Future<Me?> crateApiAccountAccountMeCached() => onMeCached!();

  @override
  Future<Identity> crateApiAccountAccountWhoami() => onWhoami!();

  @override
  Future<ChatOpenOutcome> crateApiChatChatOpenOutcome() => onChatOpenOutcome!();

  @override
  Future<void> crateApiChatChatConfigure({
    required String dataDir,
    required List<int> dbKey,
  }) => onChatConfigure!(dataDir: dataDir, dbKey: dbKey);

  @override
  Future<ChatReportResult> crateApiChatChatReport({
    required String conversationId,
    required ChatReportReason reason,
  }) => onChatReport!(conversationId: conversationId, reason: reason);

  @override
  Future<void> crateApiChatChatSetBlocked({
    required String userId,
    String? conversationId,
    required bool blocked,
  }) => onChatSetBlocked!(
    userId: userId,
    conversationId: conversationId,
    blocked: blocked,
  );

  @override
  Future<BlockedPeoplePage> crateApiChatChatBlockedPeople({String? cursor}) =>
      onChatBlockedPeople!(cursor: cursor);

  @override
  Future<BlockedPeoplePageV2> crateApiChatChatBlockedPeopleV2({
    String? cursor,
  }) => onChatBlockedPeopleV2!(cursor: cursor);

  @override
  Future<OpenedDraft> crateApiDraftDraftOpen({
    required String conversationId,
  }) => onDraftOpen!(conversationId: conversationId);

  @override
  Future<DraftSaveResult> crateApiDraftDraftSave({
    required String conversationId,
    required BigInt ticket,
    required String text,
    required bool leaving,
  }) => onDraftSave!(
    conversationId: conversationId,
    ticket: ticket,
    text: text,
    leaving: leaving,
  );

  @override
  Future<DraftSendResult> crateApiDraftDraftSend({
    required String conversationId,
    required BigInt ticket,
    required String sendId,
    required String text,
  }) => onDraftSend!(
    conversationId: conversationId,
    ticket: ticket,
    sendId: sendId,
    text: text,
  );

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}
