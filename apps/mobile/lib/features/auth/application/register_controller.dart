import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../services/secure_storage/session_store.dart';
import '../data/auth_repository.dart';
import 'submit_controller.dart';

final registerControllerProvider =
    NotifierProvider.autoDispose<RegisterController, SubmitState>(
      RegisterController.new,
    );

class RegisterController extends SubmitController {
  Future<bool> register({
    required String handle,
    required String email,
    required String password,
  }) {
    return run(() async {
      final serverUrl =
          await ref.read(sessionStoreProvider).readServerUrl() ??
          SecureSessionStore.defaultServerUrl;
      await ref
          .read(authRepositoryProvider)
          .register(
            serverUrl: serverUrl,
            handle: handle,
            email: email,
            password: password,
          );
    });
  }
}
