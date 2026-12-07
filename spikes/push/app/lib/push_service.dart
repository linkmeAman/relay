import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:firebase_core/firebase_core.dart';
import 'package:firebase_messaging/firebase_messaging.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

/// Result of registering the device with FCM (Android) or APNs (iOS).
class PushRegistration {
  const PushRegistration({
    required this.platform,
    required this.token,
  });

  /// `"android"` or `"ios"`.
  final String platform;

  /// Raw FCM registration token or hex-encoded APNs device token.
  final String token;
}

/// Abstract client so widget tests can inject a fake token provider.
abstract class PushTokenClient {
  Future<PushRegistration> registerForPush();
  Stream<String> get foregroundNotices;
}

/// Abstract client for posting the token to `spikes/push/sender serve`.
abstract class SpikeServerClient {
  Future<String> registerToken({
    required String serverBaseUrl,
    required PushRegistration registration,
  });
}

/// Real device push registration client:
/// - Android: `firebase_core` + `firebase_messaging` (`google-services.json`).
/// - iOS: native `MethodChannel('relay.spike/push')` (`UNUserNotificationCenter` + APNs).
class DefaultPushTokenClient implements PushTokenClient {
  DefaultPushTokenClient({
    MethodChannel? iosChannel,
  }) : _iosChannel = iosChannel ?? const MethodChannel('relay.spike/push');

  final MethodChannel _iosChannel;
  final StreamController<String> _notices = StreamController<String>.broadcast();
  bool _firebaseInitialized = false;

  @override
  Stream<String> get foregroundNotices => _notices.stream;

  @override
  Future<PushRegistration> registerForPush() async {
    if (Platform.isAndroid) {
      if (!_firebaseInitialized) {
        await Firebase.initializeApp();
        _firebaseInitialized = true;
      }
      final messaging = FirebaseMessaging.instance;
      await messaging.requestPermission();
      FirebaseMessaging.onMessage.listen((RemoteMessage message) {
        // SEC-001: never log message content; record only generic receipt.
        _notices.add(
          'FCM foreground notice received (id=${message.messageId ?? "none"})',
        );
      });
      final nextToken = messaging.onRegistered.first.timeout(
        const Duration(seconds: 15),
      );
      await messaging.register();
      final token = await nextToken;
      if (token.isEmpty) {
        throw StateError('FCM returned an empty registration token');
      }
      // Spike-only: SPU requires printing the token for owner copy/paste.
      // Production code MUST NEVER log push tokens (SEC-001).
      debugPrint('PUSH_SPIKE_TOKEN platform=android token=$token');
      return PushRegistration(platform: 'android', token: token);
    }

    if (Platform.isIOS) {
      final token = await _iosChannel.invokeMethod<String>('registerForPush');
      if (token == null || token.isEmpty) {
        throw StateError('APNs returned an empty device token');
      }
      // Spike-only: SPU requires printing the token for owner copy/paste.
      // Production code MUST NEVER log push tokens (SEC-001).
      debugPrint('PUSH_SPIKE_TOKEN platform=ios token=$token');
      return PushRegistration(platform: 'ios', token: token);
    }

    throw UnsupportedError(
      'Push registration is supported only on Android and iOS devices.',
    );
  }
}

/// Posts `{token, platform}` to the throwaway Rust server (`POST /register`).
class HttpSpikeServerClient implements SpikeServerClient {
  @override
  Future<String> registerToken({
    required String serverBaseUrl,
    required PushRegistration registration,
  }) async {
    final trimmed = serverBaseUrl.trim().replaceAll(RegExp(r'/+$'), '');
    final uri = Uri.parse('$trimmed/register');
    final client = HttpClient();
    try {
      final req = await client.postUrl(uri);
      req.headers.contentType = ContentType.json;
      req.write(
        jsonEncode(<String, String>{
          'platform': registration.platform,
          'token': registration.token,
        }),
      );
      final resp = await req.close();
      final body = await utf8.decoder.bind(resp).join();
      if (resp.statusCode < 200 || resp.statusCode >= 300) {
        throw HttpException('Server returned HTTP ${resp.statusCode}: $body');
      }
      return body;
    } finally {
      client.close(force: true);
    }
  }
}
