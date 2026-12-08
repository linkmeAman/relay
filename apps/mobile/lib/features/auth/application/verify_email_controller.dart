import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../services/secure_storage/session_store.dart';
import '../data/auth_repository.dart';
import 'submit_controller.dart';

final verifyEmailControllerProvider =
    NotifierProvider.autoDispose<VerifyEmailController, SubmitState>(
      VerifyEmailController.new,
    );

class VerifyEmailController extends SubmitController {
  Future<bool> verify(String token) {
    return run(() async {
      final serverUrl =
          await ref.read(sessionStoreProvider).readServerUrl() ??
          SecureSessionStore.defaultServerUrl;
      await ref
          .read(authRepositoryProvider)
          .verifyEmail(serverUrl: serverUrl, token: token);
    });
  }
}
