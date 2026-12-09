import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../services/secure_storage/session_store.dart';
import '../data/auth_repository.dart';
import 'submit_controller.dart';

final resetPasswordControllerProvider =
    NotifierProvider.autoDispose<ResetPasswordController, SubmitState>(
      ResetPasswordController.new,
    );

class ResetPasswordController extends SubmitController {
  Future<bool> reset({
    required String email,
    required String code,
    required String newPassword,
  }) {
    return run(() async {
      final serverUrl =
          await ref.read(sessionStoreProvider).readServerUrl() ??
          SecureSessionStore.defaultServerUrl;
      await ref
          .read(authRepositoryProvider)
          .resetPassword(
            serverUrl: serverUrl,
            email: email,
            code: code,
            newPassword: newPassword,
          );
    });
  }
}
