import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:relay/app/once_async.dart';

void main() {
  test('concurrent and later calls share one initialization', () async {
    final once = OnceAsync();
    final pending = Completer<void>();
    var calls = 0;
    Future<void> init() {
      calls++;
      return pending.future;
    }

    final first = once.run(init);
    final second = once.run(init);
    expect(second, same(first));
    expect(calls, 1);
    pending.complete();
    await first;
    expect(once.run(init), same(first));
    expect(calls, 1);
  });

  test('failed initialization can be retried', () async {
    final once = OnceAsync();
    var calls = 0;
    Future<void> init() async {
      if (++calls == 1) throw StateError('init failed');
    }

    await expectLater(once.run(init), throwsStateError);
    await once.run(init);
    expect(calls, 2);
  });
}
