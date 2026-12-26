import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/taste/application/introduction_controller.dart';
import 'package:relay/features/taste/application/taste_access_controller.dart';
import 'package:relay/features/taste/application/taste_result.dart';
import 'package:relay/features/taste/domain/taste_models.dart';

import '../../../support/taste_fakes.dart';

const _network = RelayFailure(RelayErrorCode.network);
const _stale = RelayFailure(RelayErrorCode.stale);

void main() {
  late FakeTasteRepository area;
  late ProviderContainer providers;
  late ProviderSubscription<TasteAccessState> screen;

  Future<void> open(TasteAccess access) async {
    area = FakeTasteRepository(access);
    providers = ProviderContainer(overrides: tasteOverrides(area));
    addTearDown(providers.dispose);
    screen = providers.listen(tasteAccessProvider, (_, _) {});
    await pumpEventQueue();
  }

  TasteAccessState state() => providers.read(tasteAccessProvider);
  TasteAccess access() => (state() as TasteAccessReady).access;
  TasteAccessController controller() =>
      providers.read(tasteAccessProvider.notifier);
  Future<TasteResult?> join() =>
      controller().join(profile: tasteProfile, introductions: false);

  /// Another account signs in.
  Future<FakeTasteRepository> changeAccount(
    TasteAccess access, {
    String account = 'b',
  }) async {
    final next = FakeTasteRepository(access);
    providers.updateOverrides(tasteOverrides(next, account: account));
    await pumpEventQueue();
    return next;
  }

  test('loads, fails and loads again', () async {
    area = FakeTasteRepository(const TasteNewcomer());
    area.failures['access'] = _network;
    providers = ProviderContainer(overrides: tasteOverrides(area));
    addTearDown(providers.dispose);
    providers.listen(tasteAccessProvider, (_, _) {});
    expect(state(), isA<TasteAccessLoading>());
    await pumpEventQueue();
    expect(state(), isA<TasteAccessFailed>());
    area.failures.clear();
    controller().reload();
    expect(state(), isA<TasteAccessLoading>());
    await pumpEventQueue();
    expect(access(), isA<TasteNewcomer>());
  });

  test('joining names the newest closed membership, once', () async {
    await open(const TasteNewcomer(newest: 'm-0'));
    final gate = area.gates['join'] = Completer<void>();
    final first = join();
    expect((state() as TasteAccessReady).changing, isTrue);
    expect(await join(), isNull);
    gate.complete();
    expect(await first, isA<TasteDone>());
    expect(area.called('join'), hasLength(1));
    expect(area.joined!.after, 'm-0');
    expect(area.joined!.adult, isTrue);
    expect(area.joined!.introductions, isFalse);
    expect(access(), isA<TasteMember>());
  });

  test('the answer to joining shows as what it is', () async {
    for (final answer in <TasteAccess>[
      const TasteUnavailable(),
      const TasteRefused(),
      const TasteNewcomer(newest: 'm-9'),
      tasteMember(id: 'm-other'),
    ]) {
      await open(const TasteNewcomer());
      area.joinAnswer = answer;
      await join();
      expect(access(), same(answer));
    }
  });

  test('a failed join changes nothing', () async {
    await open(const TasteNewcomer());
    area.failures['join'] = _network;
    expect(await join(), isA<TasteFailed>());
    expect(access(), isA<TasteNewcomer>());
    expect((state() as TasteAccessReady).changing, isFalse);
  });

  test('a refusal carries no profile', () async {
    await open(const TasteNewcomer(newest: 'm-0'));
    controller().refuse();
    await pumpEventQueue();
    expect(access(), isA<TasteRefused>());
    expect(area.joined, (
      after: 'm-0',
      adult: false,
      introductions: false,
      profile: null,
    ));
  });

  test('a refusal the network lost is no second try', () async {
    await open(const TasteNewcomer());
    area.failures['join'] = _network;
    controller().refuse();
    await pumpEventQueue();
    expect(state(), isA<TasteAccessFailed>());
    expect(await join(), isNull);
    area.failures.clear();
    controller().reload();
    await pumpEventQueue();
    expect(access(), isA<TasteRefused>());
    expect(area.called('join'), hasLength(2));
    controller().reload();
    await pumpEventQueue();
    expect(area.called('join'), hasLength(2), reason: 'the server has it');
  });

  test('a refusal for an old membership goes out again', () async {
    await open(const TasteNewcomer());
    area.joinAnswer = const TasteNewcomer(newest: 'm-5');
    controller().refuse();
    await pumpEventQueue();
    expect(state(), isA<TasteAccessFailed>());
    area.joinAnswer = null;
    controller().reload();
    await pumpEventQueue();
    expect(area.joined!.after, 'm-5');
    expect(access(), isA<TasteRefused>());
  });

  test('a refusal outlives the area and the sign-out, until the server has '
      'it', () async {
    await open(const TasteNewcomer(newest: 'm-0'));
    area.failures['join'] = _network;
    controller().refuse();
    await pumpEventQueue();
    screen.close();
    await pumpEventQueue();
    expect(providers.read(tasteAccessProvider.exists), isFalse);

    screen = providers.listen(tasteAccessProvider, (_, _) {});
    await pumpEventQueue();
    expect(state(), isA<TasteAccessFailed>(), reason: 'no second try');
    expect(area.called('access'), hasLength(1));

    await changeAccount(const TasteNewcomer());
    expect(access(), isA<TasteNewcomer>());
    final back = await changeAccount(
      const TasteNewcomer(newest: 'm-0'),
      account: 'a',
    );
    expect(back.calls, ['join']);
    expect((back.joined!.after, back.joined!.adult), ('m-0', false));
    expect(access(), isA<TasteRefused>());
    controller().reload();
    await pumpEventQueue();
    expect(back.called('join'), hasLength(1));
  });

  test('a stale join is not done: the state is read again', () async {
    await open(const TasteNewcomer(newest: 'm-0'));
    area
      ..failures['join'] = _stale
      ..current = const TasteNewcomer(newest: 'm-7');
    final result = await join();
    expect((result! as TasteFailed).failure.code, RelayErrorCode.stale);
    await pumpEventQueue();
    expect((access() as TasteNewcomer).newest, 'm-7');
  });

  test('a stale refusal is not stored and goes out again', () async {
    await open(const TasteNewcomer(newest: 'm-0'));
    area
      ..failures['join'] = _stale
      ..current = const TasteNewcomer(newest: 'm-7');
    controller().refuse();
    await pumpEventQueue();
    expect((state() as TasteAccessFailed).failure.code, RelayErrorCode.stale);
    area.failures.clear();
    controller().reload();
    await pumpEventQueue();
    expect((area.joined!.after, area.joined!.adult), ('m-7', false));
    expect(access(), isA<TasteRefused>());
  });

  test('an introduction named with the access can be reported after a failed '
      'read, although it was never opened', () async {
    await open(tasteMember(introductionId: 'i-1'));
    area.failures['access'] = _network;
    await controller().refresh();
    expect((access() as TasteUnavailable).introductionId, 'i-1');
    expect(
      await controller().report('i-1', TasteReportReason.spam),
      isA<TasteDone>(),
    );
    expect(area.called('report'), ['report i-1 spam']);
    expect(area.called('introduction'), isEmpty);
  });

  test('a reported introduction is offered no more', () async {
    await open(tasteMember());
    // The introduction is opened once and left again.
    final opened = providers.listen(introductionProvider, (_, _) {});
    await pumpEventQueue();
    opened.close();
    await pumpEventQueue();
    area.current = const TasteUnavailable(introductionId: 'i-1');
    await controller().refresh();
    area.current = tasteMember();
    await controller().report('i-1', TasteReportReason.spam);
    await pumpEventQueue();
    area.failures['access'] = _network;
    await controller().refresh();
    expect((access() as TasteUnavailable).introductionId, isNull);
  });

  test('an introduction that has ended is offered no more', () async {
    await open(tasteMember(introductionId: 'i-1'));
    area.current = tasteMember();
    await controller().refresh();
    area.failures['access'] = _network;
    await controller().refresh();
    final closed = access() as TasteUnavailable;
    expect((closed.leaveId, closed.introductionId), ('m-1', null));
  });

  test('an older read does not undo a newer introduction', () async {
    await open(tasteMember());
    final gate = area.gates['access'] = Completer<void>();
    final reading = controller().refresh();
    // The introduction is opened meanwhile and left again.
    final opened = providers.listen(introductionProvider, (_, _) {});
    await pumpEventQueue();
    opened.close();
    await pumpEventQueue();
    gate.complete();
    await reading;
    area.failures['access'] = _network;
    await controller().refresh();
    expect((access() as TasteUnavailable).introductionId, 'i-1');
  });

  test('a report keeps the way out when the next read fails', () async {
    await open(const TasteUnavailable(leaveId: 'm-1', introductionId: 'i-1'));
    area.failures['access'] = _network;
    expect(
      await controller().report('i-1', TasteReportReason.spam),
      isA<TasteDone>(),
    );
    await pumpEventQueue();
    final closed = access() as TasteUnavailable;
    expect(
      (closed.leaveId, closed.introductionId, closed.retry),
      ('m-1', null, true),
    );
    expect(await controller().leave('m-1'), isA<TasteDone>());
  });

  test('a refusal waits while the area is closed', () async {
    await open(const TasteNewcomer());
    area
      ..failures['join'] = const RelayFailure(RelayErrorCode.unknown)
      ..current = const TasteUnavailable();
    controller().refuse();
    await pumpEventQueue();
    expect(access(), isA<TasteUnavailable>());
    area
      ..failures.clear()
      ..current = const TasteNewcomer();
    expect(await controller().refresh(), isNull);
    expect(access(), isA<TasteRefused>());
  });

  test('a change goes on after the area closed, and only once', () async {
    final asks = <String, Future<TasteResult?> Function()>{
      'join': join,
      'setPaused': () => controller().setPaused(
        ((state() as TasteAccessReady).access as TasteMember).membership,
        true,
      ),
      'leave': () => controller().leave('m-1'),
    };
    for (final MapEntry(key: name, value: ask) in asks.entries) {
      for (final fails in [false, true]) {
        await open(name == 'join' ? const TasteNewcomer() : tasteMember());
        final gate = area.gates[name] = Completer<void>();
        if (fails) area.failures[name] = _network;
        final result = ask();
        screen.close();
        await pumpEventQueue();
        screen = providers.listen(tasteAccessProvider, (_, _) {});
        expect((state() as TasteAccessReady).changing, isTrue, reason: name);
        expect(await ask(), isNull, reason: name);
        gate.complete();
        expect(
          await result,
          fails ? isA<TasteFailed>() : isA<TasteDone>(),
          reason: name,
        );
        await pumpEventQueue();
        expect((state() as TasteAccessReady).changing, isFalse);
        expect(area.called(name), hasLength(1), reason: name);
        screen.close();
        await pumpEventQueue();
        expect(providers.read(tasteAccessProvider.exists), isFalse);
      }
    }
  });

  test('somebody off the list reports the open introduction', () async {
    await open(const TasteUnavailable(introductionId: 'i-1'));
    expect(
      await controller().report('i-other', TasteReportReason.spam),
      isNull,
    );
    area.failures['report'] = _network;
    expect(
      await controller().report('i-1', TasteReportReason.spam),
      isA<TasteFailed>(),
    );
    area
      ..failures.clear()
      ..current = const TasteUnavailable();
    expect(
      await controller().report('i-1', TasteReportReason.spam),
      isA<TasteDone>(),
    );
    await pumpEventQueue();
    expect((access() as TasteUnavailable).introductionId, isNull);
    expect(area.calls.toSet(), {'access', 'report i-1 spam'});
  });

  test('changes run one at a time and show the confirmed state', () async {
    await open(tasteMember());
    final membership = (access() as TasteMember).membership;
    final gate = area.gates['setPaused'] = Completer<void>();
    final first = controller().setPaused(membership, true);
    expect(await controller().setPaused(membership, true), isNull);
    expect(await controller().setIntroductions(membership, false), isNull);
    expect((access() as TasteMember).membership.paused, isFalse);
    gate.complete();
    expect(await first, isA<TasteDone>());
    final now = (access() as TasteMember).membership;
    expect((now.paused, now.generation), (true, 1));
    expect(area.called('setPaused'), hasLength(1));
  });

  test('a stale change is refused and the state is read again', () async {
    await open(tasteMember());
    final membership = (access() as TasteMember).membership;
    area
      ..failures['setPaused'] = _stale
      ..current = tasteMember(introductions: false);
    final result = await controller().setPaused(membership, true);
    expect((result! as TasteFailed).failure.code, RelayErrorCode.stale);
    await pumpEventQueue();
    expect((access() as TasteMember).membership.introductions, isFalse);
  });

  test('a read that began before a change does not undo it', () async {
    await open(tasteMember());
    final gate = area.gates['access'] = Completer<void>();
    final reading = controller().refresh();
    await controller().setPaused((access() as TasteMember).membership, true);
    area.current = tasteMember();
    gate.complete();
    await reading;
    expect((access() as TasteMember).membership.paused, isTrue);
  });

  test('a failed refresh closes the area and keeps what can be left and '
      'reported', () async {
    await open(tasteMember());
    providers.listen(introductionProvider, (_, _) {});
    await pumpEventQueue();
    area.failures['access'] = _network;
    for (var attempt = 0; attempt < 2; attempt += 1) {
      expect(await controller().refresh(), _network);
      final closed = access() as TasteUnavailable;
      expect(
        (closed.leaveId, closed.introductionId, closed.retry),
        ('m-1', 'i-1', true),
      );
    }
    area.failures.clear();
    expect(await controller().refresh(), isNull);
    expect(access(), isA<TasteMember>());
  });

  test('leaving works for members and for closed-out people', () async {
    for (final before in <TasteAccess>[
      tasteMember(),
      const TasteUnavailable(leaveId: 'm-1'),
    ]) {
      await open(before);
      expect(await controller().leave('m-other'), isNull);
      expect(await controller().leave('m-1'), isA<TasteDone>());
      await pumpEventQueue();
      expect(access(), same(area.current));
      expect(area.called('leave'), ['leave m-1']);
    }
  });

  test('a failed leave leaves everything as it was', () async {
    await open(tasteMember());
    area.failures['leave'] = _network;
    expect(await controller().leave('m-1'), isA<TasteFailed>());
    expect(access(), isA<TasteMember>());
  });

  group('after an account change', () {
    test('no late answer of the old account counts', () async {
      final asks = <String, Future<TasteResult?> Function(TasteAccess)>{
        'join': (_) => join(),
        'setPaused': (a) =>
            controller().setPaused((a as TasteMember).membership, true),
        'leave': (_) => controller().leave('m-1'),
      };
      for (final MapEntry(key: name, value: ask) in asks.entries) {
        for (final fails in [false, true]) {
          await open(name == 'join' ? const TasteNewcomer() : tasteMember());
          final old = area;
          final gate = old.gates[name] = Completer<void>();
          if (fails) old.failures[name] = _stale;
          final result = ask(access());
          final next = await changeAccount(const TasteNewcomer(newest: 'b'));
          gate.complete();
          expect(await result, isNull, reason: name);
          await pumpEventQueue();
          expect(access(), same(next.current), reason: name);
          expect(next.calls, ['access'], reason: name);
        }
      }
    });

    test('a refusal does not move to the new account', () async {
      await open(const TasteNewcomer());
      area.failures['join'] = _network;
      controller().refuse();
      await pumpEventQueue();
      final next = await changeAccount(const TasteNewcomer());
      expect(access(), isA<TasteNewcomer>());
      expect(next.calls, ['access']);
    });

    test('a change meant for the old membership is not asked', () async {
      await open(tasteMember(id: 'a'));
      final membership = (access() as TasteMember).membership;
      final next = await changeAccount(tasteMember(id: 'b'));
      expect(await controller().setPaused(membership, true), isNull);
      expect(await controller().leave('a'), isNull);
      expect(next.calls, ['access']);
    });
  });
}
