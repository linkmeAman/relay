import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../services/secure_storage/session_store.dart';
import '../data/auth_repository.dart';
import 'submit_controller.dart';

final forgotPasswordControllerProvider =
    NotifierProvider.autoDispose<ForgotPasswordController, SubmitState>(
      ForgotPasswordController.new,
    );

class ForgotPasswordController extends SubmitController {
  Future<bool> request(String email) {
    return run(() async {
      final serverUrl =
          await ref.read(sessionStoreProvider).readServerUrl() ??
          SecureSessionStore.defaultServerUrl;
      await ref
          .read(authRepositoryProvider)
          .forgotPassword(serverUrl: serverUrl, email: email);
    });
  }
}
