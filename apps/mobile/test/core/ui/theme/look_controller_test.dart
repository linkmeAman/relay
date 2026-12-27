import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/ui/theme/look_controller.dart';
import 'package:relay/core/ui/theme/relay_look.dart';

void main() {
  test('saves in tap order and keeps the last choice', () async {
    final first = Completer<void>();
    final calls = <RelayLook>[];
    final container = ProviderContainer(
      overrides: [
        saveLookProvider.overrideWithValue((look) async {
          calls.add(look);
          if (calls.length == 1) await first.future;
        }),
      ],
    );
    addTearDown(container.dispose);
    final controller = container.read(lookControllerProvider.notifier);
    controller.select(RelayLook.sunset);
    await Future<void>.delayed(Duration.zero);
    controller.select(RelayLook.pop);
    expect(container.read(lookControllerProvider).look, RelayLook.pop);
    expect(calls, [RelayLook.sunset]);
    first.complete();
    await Future<void>.delayed(Duration.zero);
    expect(calls, [RelayLook.sunset, RelayLook.pop]);
    expect(container.read(lookControllerProvider).look, RelayLook.pop);
  });

  test('failure retains choice and retry saves it', () async {
    var fail = true;
    final container = ProviderContainer(
      overrides: [
        saveLookProvider.overrideWithValue((look) async {
          if (fail) throw StateError('storage');
        }),
      ],
    );
    addTearDown(container.dispose);
    final controller = container.read(lookControllerProvider.notifier);
    controller.select(RelayLook.pop);
    await Future<void>.delayed(Duration.zero);
    expect(container.read(lookControllerProvider).look, RelayLook.pop);
    expect(container.read(lookControllerProvider).failed, isTrue);
    fail = false;
    controller.retry();
    await Future<void>.delayed(Duration.zero);
    expect(container.read(lookControllerProvider).failed, isFalse);
  });

  test(
    'an older failed save does not report failure for a newer choice',
    () async {
      final first = Completer<void>();
      final second = Completer<void>();
      final container = ProviderContainer(
        overrides: [
          saveLookProvider.overrideWithValue(
            (look) => look == RelayLook.sunset ? first.future : second.future,
          ),
        ],
      );
      addTearDown(container.dispose);
      final controller = container.read(lookControllerProvider.notifier);
      controller.select(RelayLook.sunset);
      await Future<void>.delayed(Duration.zero);
      controller.select(RelayLook.pop);
      first.completeError(StateError('storage'));
      await Future<void>.delayed(Duration.zero);
      expect(container.read(lookControllerProvider).look, RelayLook.pop);
      expect(container.read(lookControllerProvider).failed, isFalse);
      second.complete();
      await Future<void>.delayed(Duration.zero);
      expect(container.read(lookControllerProvider).failed, isFalse);
    },
  );
}
