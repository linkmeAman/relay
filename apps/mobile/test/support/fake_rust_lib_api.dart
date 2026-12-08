import 'package:relay/bridge/generated/api/account.dart';
import 'package:relay/bridge/generated/frb_generated.dart';

class FakeRustLibApi implements RustLibApi {
  Future<void> Function({
    required String handle,
    required String email,
    required String password,
  })?
  onRegister;
  Future<void> Function({required String token})? onVerifyEmail;
  Future<StoredSession> Function({
    required String handle,
    required String password,
  })?
  onLogin;
  Future<StoredSession> Function({required StoredSession stored})? onRestore;
  Future<void> Function({required String email})? onForgotPassword;
  Future<void> Function({required String token, required String newPassword})?
  onResetPassword;
  Future<void> Function()? onLogout;
  Future<Identity> Function()? onWhoami;
  Future<List<Device>> Function()? onListDevices;
  Future<void> Function({required String id})? onRevokeDevice;
  Future<User> Function({required String handle})? onLookup;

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
    required String token,
    required String newPassword,
  }) => onResetPassword!(token: token, newPassword: newPassword);

  @override
  Future<StoredSession> crateApiAccountAccountRestore({
    required StoredSession stored,
  }) => onRestore!(stored: stored);

  @override
  Future<void> crateApiAccountAccountRevokeDevice({required String id}) =>
      onRevokeDevice!(id: id);

  @override
  Future<void> crateApiAccountAccountVerifyEmail({required String token}) =>
      onVerifyEmail!(token: token);

  @override
  Future<Identity> crateApiAccountAccountWhoami() => onWhoami!();

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}
