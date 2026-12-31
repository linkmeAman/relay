import 'package:material_ui/material_ui.dart';

/// Shows the floating snackbar of `design/11` §3: radius `sm`, inverse
/// colors, the action in `inversePrimary` (all from the theme). It lasts 4 s,
/// or 8 s when it has an action, so there is time to reach it. With a screen
/// reader an action waits until the person answers.
abstract final class RelaySnackbar {
  static const Duration duration = Duration(seconds: 4);
  static const Duration durationWithAction = Duration(seconds: 8);

  static ScaffoldFeatureController<SnackBar, SnackBarClosedReason> show(
    BuildContext context, {
    required String message,
    String? actionLabel,
    VoidCallback? onAction,
  }) {
    final messenger = ScaffoldMessenger.of(context);
    messenger.hideCurrentSnackBar();
    final hasAction = actionLabel != null && onAction != null;
    return messenger.showSnackBar(
      SnackBar(
        content: Text(message),
        duration: hasAction ? durationWithAction : duration,
        // Without this every bar with an action stays until it is tapped.
        persist: hasAction && MediaQuery.accessibleNavigationOf(context),
        action: hasAction
            ? SnackBarAction(label: actionLabel, onPressed: onAction)
            : null,
      ),
    );
  }
}
