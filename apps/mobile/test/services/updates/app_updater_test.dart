import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/services/updates/app_updater.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  const channel = MethodChannel('relay/updates');
  final messenger =
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
  final updater = MethodChannelAppUpdater(platform: TargetPlatform.android);
  void answer(Object? Function(MethodCall) f) =>
      messenger.setMockMethodCallHandler(channel, (call) async => f(call));
  tearDown(() => messenger.setMockMethodCallHandler(channel, null));

  test('maps all download answers and rejects unknown answers', () async {
    for (final entry in <String, Type>{
      'nothing': UpdateNothing,
      'running': UpdateRunning,
      'waiting': UpdateWaiting,
      'finished': UpdateFinished,
      'failed': UpdateFailed,
      'other': UpdateNothing,
    }.entries) {
      answer(
        (_) => {
          'build': 7,
          'version': '0.4.0',
          'name': 'relay-v0.4.0-android.apk',
          'size': 10,
          'sha256': 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',
          'status': entry.key,
          'bytes': 1,
          'total': 2,
          'reason': entry.key == 'failed' ? 'no_room' : 'wifi',
          'later': false,
        },
      );
      expect((await updater.readState()).download.runtimeType, entry.value);
    }
  });
  test('platform errors and absent handlers are empty', () async {
    answer((_) => throw PlatformException(code: 'error'));
    expect((await updater.readState()).download, isA<UpdateNothing>());
    messenger.setMockMethodCallHandler(channel, null);
    expect((await updater.readState()).download, isA<UpdateNothing>());
    expect(
      (await MethodChannelAppUpdater(
        platform: TargetPlatform.iOS,
      ).readState()).download,
      isA<UpdateNothing>(),
    );
  });
  test('preserves offer, postponement, progress and reason values', () async {
    const sha =
        'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa';
    var status = 'running';
    var reason = 'wifi';
    answer(
      (_) => {
        'build': 7,
        'version': '0.4.0',
        'name': 'relay-v0.4.0-android.apk',
        'size': 10,
        'sha256': sha,
        'status': status,
        'bytes': 3,
        'total': 10,
        'reason': reason,
        'later': true,
      },
    );
    final state = await updater.readState();
    expect(state.offer?.build, 7);
    expect(state.offer?.version, '0.4.0');
    expect(state.offer?.name, 'relay-v0.4.0-android.apk');
    expect(state.offer?.size, 10);
    expect(state.offer?.sha256, sha);
    expect(state.later, isTrue);
    expect((state.download as UpdateRunning).bytes, 3);
    expect((state.download as UpdateRunning).total, 10);
    status = 'waiting';
    for (final value in ['wifi', 'connection', 'retry']) {
      reason = value;
      expect(
        ((await updater.readState()).download as UpdateWaiting).reason,
        value,
      );
    }
    status = 'failed';
    for (final value in ['no_room', 'not_found', 'refused', 'unknown']) {
      reason = value;
      expect(
        ((await updater.readState()).download as UpdateFailed).reason,
        value,
      );
    }
  });
  test('sends actions and reads device information', () async {
    final calls = <MethodCall>[];
    answer((call) {
      calls.add(call);
      if (call.method == 'deviceInfo') {
        return {
          'build': 2,
          'sdk': 35,
          'abis': ['arm64-v8a', 'armeabi-v7a'],
        };
      }
      return null;
    });
    const offer = UpdateOffer(
      build: 7,
      version: '0.4.0',
      name: 'relay-v0.4.0-android.apk',
      size: 10,
      sha256: 'hash',
    );
    await updater.offerSeen(offer);
    await updater.download(offer, true, 'Update');
    await updater.later(7);
    await updater.cancel();
    await updater.offerWithdrawn();
    final info = await updater.deviceInfo();
    expect(info?.build, 2);
    expect(info?.sdk, 35);
    expect(info?.abis, ['arm64-v8a', 'armeabi-v7a']);
    expect(calls.map((call) => call.method), [
      'offerSeen',
      'download',
      'later',
      'cancel',
      'offerWithdrawn',
      'deviceInfo',
    ]);
    expect((calls[1].arguments as Map)['mobileDataAgreed'], true);
  });
  test('malformed finished result is empty', () async {
    answer((_) => {'status': 'finished'});
    expect((await updater.readState()).download, isA<UpdateNothing>());
  });
  test('download reports only true from Android', () async {
    const offer = UpdateOffer(
      build: 7,
      version: '0.4.0',
      name: 'relay-v0.4.0-android.apk',
      size: 10,
      sha256: 'hash',
    );
    for (final value in [true, false, null, 'true', 1]) {
      answer((_) => value);
      expect(await updater.download(offer, false, 'Update'), value == true);
    }
    answer((_) => throw PlatformException(code: 'error'));
    expect(await updater.download(offer, false, 'Update'), false);
    messenger.setMockMethodCallHandler(channel, null);
    expect(await updater.download(offer, false, 'Update'), false);
    expect(
      await MethodChannelAppUpdater(platform: TargetPlatform.iOS)
          .download(offer, false, 'Update'),
      false,
    );
    expect(
      await const UnavailableAppUpdater().download(offer, false, 'Update'),
      false,
    );
  });
}
