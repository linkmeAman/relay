import 'package:flutter/gestures.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/features/auth/presentation/widgets/resend_countdown.dart';

class _Clock extends SamplingClock {
  _Clock(this.readTime);

  final DateTime Function() readTime;

  @override
  DateTime now() => readTime();
}

class _Binding extends AutomatedTestWidgetsFlutterBinding {
  Duration clockJump = Duration.zero;

  @override
  SamplingClock get samplingClock => _Clock(() => clock.now().add(clockJump));
}

class _Countdown extends StatefulWidget {
  const _Countdown({super.key});

  @override
  State<_Countdown> createState() => _CountdownState();
}

class _CountdownState extends State<_Countdown> with ResendCountdown {
  @override
  void initState() {
    super.initState();
    startResendCountdown();
  }

  @override
  Widget build(BuildContext context) => const SizedBox();
}

void main() {
  final binding = _Binding();
  setUp(() => binding.clockJump = Duration.zero);

  test('remaining seconds round up and stop at the deadline', () {
    final now = DateTime.utc(2026, 12, 10);
    expect(
      resendSecondsRemaining(now.add(const Duration(seconds: 60)), now),
      60,
    );
    expect(
      resendSecondsRemaining(
        now.add(const Duration(microseconds: 1000001)),
        now,
      ),
      2,
    );
    expect(
      resendSecondsRemaining(now.add(const Duration(microseconds: 1)), now),
      1,
    );
    expect(resendSecondsRemaining(now, now), 0);
    expect(
      resendSecondsRemaining(now, now.add(const Duration(seconds: 30))),
      0,
    );
  });

  testWidgets('one late tick catches up to an elapsed deadline', (
    tester,
  ) async {
    final key = GlobalKey<_CountdownState>();
    await tester.pumpWidget(_Countdown(key: key));
    expect(key.currentState!.resendSecondsLeft, 60);

    // Wall time advances while periodic callbacks are suspended.
    binding.clockJump = const Duration(seconds: 60);
    await tester.pump(const Duration(seconds: 1));
    expect(key.currentState!.resendSecondsLeft, 0);
    await tester.pumpWidget(const SizedBox());
  });

  testWidgets(
    'restarting replaces the deadline and dispose cancels the timer',
    (tester) async {
      final key = GlobalKey<_CountdownState>();
      await tester.pumpWidget(_Countdown(key: key));
      await tester.pump(const Duration(seconds: 30));
      expect(key.currentState!.resendSecondsLeft, 30);

      key.currentState!.startResendCountdown();
      expect(key.currentState!.resendSecondsLeft, 60);
      await tester.pump(const Duration(seconds: 30));
      expect(key.currentState!.resendSecondsLeft, 30);
      await tester.pumpWidget(const SizedBox());
      await tester.pump(const Duration(seconds: 60));
      expect(tester.takeException(), isNull);
    },
  );

  testWidgets('each address has its own countdown, which ends on time', (
    tester,
  ) async {
    final key = GlobalKey<_CountdownState>();
    await tester.pumpWidget(_Countdown(key: key));
    final state = key.currentState!;
    List<int> left() => [
      state.resendSecondsFor('a@example.com'),
      state.resendSecondsFor('b@example.com'),
    ];
    expect(left(), [0, 0]);

    state.startResendCountdown(' A@Example.com ');
    await tester.pump(const Duration(milliseconds: 20500));
    state.startResendCountdown('b@example.com');
    expect(left(), [40, 60]);

    await tester.pump(const Duration(milliseconds: 39499));
    expect(left(), [1, 21]);
    await tester.pump(const Duration(milliseconds: 1));
    expect(left(), [0, 21]);

    await tester.pump(const Duration(milliseconds: 20499));
    expect(left(), [0, 1]);
    await tester.pump(const Duration(milliseconds: 1));
    expect(left(), [0, 0]);
  });
}
