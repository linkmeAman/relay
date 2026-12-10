import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/services/mail_app/mail_app_launcher.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  const channel = MethodChannel(MethodChannelMailAppLauncher.channelName);
  final messenger =
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
  late List<String> calls;

  void handle(Object? Function(MethodCall call) answer) {
    messenger.setMockMethodCallHandler(channel, (call) async {
      calls.add(call.method);
      return answer(call);
    });
  }

  setUp(() => calls = []);
  tearDown(() => messenger.setMockMethodCallHandler(channel, null));

  test('android asks the channel and returns its answer', () async {
    handle((call) => true);
    final launcher = MethodChannelMailAppLauncher(
      platform: TargetPlatform.android,
    );

    expect(await launcher.isAvailable(), isTrue);
    expect(await launcher.open(), isTrue);
    expect(calls, ['isAvailable', 'open']);
  });

  test('android reports false when the channel says so', () async {
    handle((call) => false);
    final launcher = MethodChannelMailAppLauncher(
      platform: TargetPlatform.android,
    );

    expect(await launcher.isAvailable(), isFalse);
    expect(await launcher.open(), isFalse);
  });

  test('a platform error or a null answer reads as false', () async {
    handle((call) => throw PlatformException(code: 'boom'));
    final launcher = MethodChannelMailAppLauncher(
      platform: TargetPlatform.android,
    );
    expect(await launcher.open(), isFalse);

    handle((call) => null);
    expect(await launcher.isAvailable(), isFalse);
  });

  test('a missing handler reads as false', () async {
    final launcher = MethodChannelMailAppLauncher(
      platform: TargetPlatform.android,
    );
    expect(await launcher.isAvailable(), isFalse);
  });

  test('iOS returns false without calling the channel', () async {
    handle((call) => true);
    final launcher = MethodChannelMailAppLauncher(platform: TargetPlatform.iOS);

    expect(await launcher.isAvailable(), isFalse);
    expect(await launcher.open(), isFalse);
    expect(calls, isEmpty);
  });

  test('the default launcher is unavailable', () async {
    const launcher = UnavailableMailAppLauncher();
    expect(await launcher.isAvailable(), isFalse);
    expect(await launcher.open(), isFalse);
  });
}
