import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:relay_push_spike/main.dart';
import 'package:relay_push_spike/push_service.dart';

class _FakePushTokenClient implements PushTokenClient {
  _FakePushTokenClient({this.registration, this.error});

  final PushRegistration? registration;
  final Object? error;
  final StreamController<String> _notices = StreamController<String>.broadcast();

  @override
  Stream<String> get foregroundNotices => _notices.stream;

  @override
  Future<PushRegistration> registerForPush() async {
    if (error != null) {
      throw error!;
    }
    return registration!;
  }
}

class _FakeServerClient implements SpikeServerClient {
  String? lastUrl;
  PushRegistration? lastRegistration;

  @override
  Future<String> registerToken({
    required String serverBaseUrl,
    required PushRegistration registration,
  }) async {
    lastUrl = serverBaseUrl;
    lastRegistration = registration;
    return '{"status":"registered","platform":"${registration.platform}","token_fingerprint":"sha256:abcd..ef"}';
  }
}

void main() {
  testWidgets('registers device push token and posts to throwaway server', (
    WidgetTester tester,
  ) async {
    final tokenClient = _FakePushTokenClient(
      registration: const PushRegistration(
        platform: 'android',
        token: 'fake-fcm-token-123',
      ),
    );
    final serverClient = _FakeServerClient();

    await tester.pumpWidget(
      PushSpikeApp(tokenClient: tokenClient, serverClient: serverClient),
    );

    expect(find.text('Not registered yet'), findsOneWidget);
    await tester.tap(find.text('Register for Push'));
    await tester.pumpAndSettle();

    expect(find.text('Registered on android'), findsOneWidget);
    expect(find.text('Platform: android'), findsOneWidget);
    expect(find.text('Token: fake-fcm-token-123'), findsOneWidget);

    await tester.tap(find.text('Register Token with Throwaway Server'));
    await tester.pumpAndSettle();

    expect(serverClient.lastUrl, 'http://127.0.0.1:8080');
    expect(serverClient.lastRegistration?.token, 'fake-fcm-token-123');
    expect(
      find.textContaining('"status":"registered"'),
      findsOneWidget,
    );
  });

  testWidgets('displays error when push registration fails', (
    WidgetTester tester,
  ) async {
    final tokenClient = _FakePushTokenClient(
      error: StateError('Missing google-services.json'),
    );
    final serverClient = _FakeServerClient();

    await tester.pumpWidget(
      PushSpikeApp(tokenClient: tokenClient, serverClient: serverClient),
    );

    await tester.tap(find.text('Register for Push'));
    await tester.pumpAndSettle();

    expect(
      find.textContaining('Push registration failed:'),
      findsOneWidget,
    );
  });
}
