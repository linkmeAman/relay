import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_typography.dart';

/// The resend cooldown of the code screens: 60 s, matching the server
/// (ADR-031, `design/13` §4.4). The server spaces the codes of each address,
/// so a screen whose address can change keeps one countdown per address. The
/// timers live in the screen's `State`, end with their countdown and are
/// cancelled on dispose.
mixin ResendCountdown<T extends StatefulWidget> on State<T> {
  static const int cooldownSeconds = 60;

  /// The running countdowns by [emailKey]; one that ends is removed.
  final Map<String, ({Timer timer, int left})> _countdowns = {};

  /// Seconds until a new code may be sent on a screen with one countdown; 0
  /// when it may.
  int get resendSecondsLeft => resendSecondsFor('');

  /// Seconds until a new code may be sent to [email]; 0 when it may.
  int resendSecondsFor(String email) => _countdowns[emailKey(email)]?.left ?? 0;

  /// Starts (or restarts) the cooldown of [email]; a screen with one
  /// countdown names none.
  void startResendCountdown([String email = '']) {
    final key = emailKey(email);
    _countdowns[key]?.timer.cancel();
    // The binding clock follows wall time and Flutter's virtual test time.
    final clock = WidgetsBinding.instance.samplingClock;
    final deadline = clock.now().add(const Duration(seconds: cooldownSeconds));
    final timer = Timer.periodic(const Duration(seconds: 1), (timer) {
      if (!mounted) return timer.cancel();
      _setLeft(key, timer, resendSecondsRemaining(deadline, clock.now()));
    });
    _setLeft(key, timer, cooldownSeconds);
  }

  void _setLeft(String key, Timer timer, int left) {
    void update() {
      if (left > 0) {
        _countdowns[key] = (timer: timer, left: left);
      } else {
        timer.cancel();
        _countdowns.remove(key);
      }
    }

    // Called from initState too, where a rebuild is already coming.
    if (context.mounted && (context as Element).dirty) {
      update();
    } else {
      setState(update);
    }
  }

  @override
  void dispose() {
    for (final countdown in _countdowns.values) {
      countdown.timer.cancel();
    }
    super.dispose();
  }
}

/// [email] as the server compares it: trimmed, without case.
String emailKey(String email) => email.trim().toLowerCase();

/// Whole seconds until [deadline], rounded up so resending is never early.
int resendSecondsRemaining(DateTime deadline, DateTime now) {
  final remaining = deadline.difference(now).inMicroseconds;
  return remaining <= 0
      ? 0
      : (remaining / Duration.microsecondsPerSecond).ceil();
}

/// `m:ss`, as the countdown shows it.
String formatCountdown(int seconds) {
  final clamped = seconds < 0 ? 0 : seconds;
  final rest = (clamped % 60).toString().padLeft(2, '0');
  return '${clamped ~/ 60}:$rest';
}

/// "Resend code in 0:42" while [secondsLeft] runs, then a text button with
/// [label] (`design/13` §4.4).
class ResendCodeButton extends StatelessWidget {
  const ResendCodeButton({
    super.key,
    required this.secondsLeft,
    required this.label,
    required this.onPressed,
    this.loading = false,
  });

  final int secondsLeft;
  final String label;
  final VoidCallback? onPressed;
  final bool loading;

  @override
  Widget build(BuildContext context) {
    if (secondsLeft <= 0) {
      return Center(
        child: RelayButton(
          label: label,
          variant: RelayButtonVariant.text,
          loading: loading,
          onPressed: onPressed,
        ),
      );
    }
    final theme = Theme.of(context);
    return ConstrainedBox(
      constraints: const BoxConstraints(minHeight: RelaySize.touch),
      child: Center(
        child: Text(
          AppLocalizations.of(context)
              .codeResendIn(formatCountdown(secondsLeft)),
          textAlign: TextAlign.center,
          style: theme.textTheme.bodyMedium?.copyWith(
            color: theme.colorScheme.onSurfaceVariant,
            fontFeatures: RelayTypography.tabular,
          ),
        ),
      ),
    );
  }
}
