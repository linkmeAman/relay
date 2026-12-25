import 'package:relay/bridge/generated/api/account.dart';
import 'package:relay/bridge/generated/api/chat.dart';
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
  Future<void> Function()? onLogout;
  Future<Identity> Function()? onWhoami;
  Future<List<Device>> Function()? onListDevices;
  Future<void> Function({required String id})? onRevokeDevice;
  Future<User> Function({required String handle})? onLookup;
  Future<ChatOpenOutcome> Function()? onChatOpenOutcome;
  Future<void> Function({required String dataDir, required List<int> dbKey})?
  onChatConfigure;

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
  Future<void> crateApiAccountAccountLogout() => onLogout!();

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
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}
