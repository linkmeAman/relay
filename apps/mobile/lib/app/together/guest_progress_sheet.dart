import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../core/errors/relay_error_text.dart';
import '../../core/errors/relay_failure.dart';
import '../../core/l10n/app_localizations.dart';
import '../../core/ui/components/relay_banner.dart';
import '../../core/ui/components/relay_button.dart';
import '../../core/ui/components/relay_sheet.dart';
import '../../core/ui/components/relay_snackbar.dart';
import '../../core/ui/tokens/relay_spacing.dart';
import '../../features/auth/application/session_controller.dart';
import '../../features/auth/application/session_state.dart';
import '../../features/campfire/application/campfire_play_controller.dart';
import '../../features/campfire/data/guest_campfire_repository.dart';
import '../../features/chat/application/chat_providers.dart';
import '../../services/secure_storage/session_store.dart';

final guestProgressProvider = FutureProvider.autoDispose<GuestProgress?>((
  ref,
) async {
  final session = ref.watch(sessionControllerProvider);
  final guest = ref.watch(guestCampfireProvider);
  if (session.status != SessionStatus.signedIn || guest == null) return null;
  return guest.progress();
}, retry: (_, _) => null);

/// The answer, unless a newer one is on its way.
GuestProgress? settledGuestProgress(AsyncValue<GuestProgress?> progress) =>
    progress.isLoading ? null : progress.value;

/// Asks again when the last answer was a failure. For a page that comes into
/// sight, so after this frame.
void retryGuestProgress(WidgetRef ref) {
  if (!ref.read(guestProgressProvider.exists) ||
      !ref.read(guestProgressProvider).hasError) {
    return;
  }
  WidgetsBinding.instance.addPostFrameCallback((_) {
    if (ref.context.mounted) ref.invalidate(guestProgressProvider);
  });
}

final _askedProvider = Provider<Set<SessionIdentity>>((ref) => {});

/// Prompts once after an interactive sign-in, when nothing lies over Chats.
class GuestProgressPrompt extends ConsumerStatefulWidget {
  const GuestProgressPrompt({super.key, required this.child});
  final Widget child;

  @override
  ConsumerState<GuestProgressPrompt> createState() =>
      _GuestProgressPromptState();
}

class _GuestProgressPromptState extends ConsumerState<GuestProgressPrompt> {
  bool _inSight = false;
  bool _waiting = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final before = _inSight;
    _inSight =
        TickerMode.valuesOf(context).enabled &&
        (ModalRoute.isCurrentOf(context) ?? true);
    if (_inSight && !before) retryGuestProgress(ref);
  }

  /// The route over Chats: a page, a sheet or a dialog, also over the whole
  /// Memes shell, whose own navigator does not know about it.
  Route<Object?>? _cover() {
    var route = ModalRoute.of(context);
    while (route != null) {
      final navigator = route.navigator!;
      Route<Object?>? top;
      navigator.popUntil((candidate) {
        top = candidate;
        return true;
      });
      if (top != route) return top;
      route = ModalRoute.of(navigator.context);
    }
    return null;
  }

  Future<void> _ask() async {
    if (_waiting || !mounted) return;
    _waiting = true;
    for (var cover = _cover(); cover != null; cover = _cover()) {
      await cover.popped;
      if (!mounted) return;
    }
    _waiting = false;
    // Out of sight, or with a newer answer on its way, the next build asks.
    if (!_inSight) return;
    final session = ref.read(sessionControllerProvider);
    final identity = session.identity;
    final handle = ref.read(myHandleProvider).value;
    final progress = settledGuestProgress(ref.read(guestProgressProvider));
    if (session.status != SessionStatus.signedIn ||
        !session.interactive ||
        identity == null ||
        handle == null ||
        progress == null ||
        !progress.newForAccount ||
        !ref.read(_askedProvider).add(identity)) {
      return;
    }
    await showGuestProgressSheet(context, identity, handle, progress);
  }

  @override
  Widget build(BuildContext context) {
    final session = ref.watch(sessionControllerProvider);
    if (ref.watch(guestCampfireProvider) != null &&
        session.status == SessionStatus.signedIn &&
        session.interactive) {
      final handle = ref.watch(myHandleProvider).value;
      final progress = settledGuestProgress(ref.watch(guestProgressProvider));
      if (handle != null && progress != null && progress.newForAccount) {
        WidgetsBinding.instance.addPostFrameCallback((_) => _ask());
      }
    }
    return widget.child;
  }
}

Future<void> showGuestProgressSheet(
  BuildContext context,
  SessionIdentity identity,
  String handle,
  GuestProgress progress,
) async {
  final l10n = AppLocalizations.of(context);
  await RelaySheet.show<void>(
    // Over the bottom bar of the Memes build, which would lie on the buttons.
    Navigator.of(context, rootNavigator: true).context,
    title: l10n.guestSaveTitle(handle),
    draggable: false,
    child: _SaveProgress(identity: identity, progress: progress),
  );
}

class _SaveProgress extends ConsumerStatefulWidget {
  const _SaveProgress({required this.identity, required this.progress});
  final SessionIdentity identity;
  final GuestProgress progress;

  @override
  ConsumerState<_SaveProgress> createState() => _SaveProgressState();
}

class _SaveProgressState extends ConsumerState<_SaveProgress> {
  bool _saving = false;
  RelayFailure? _failure;

  Future<void> _save() async {
    final session = ref.read(sessionControllerProvider);
    if (_saving ||
        session.status != SessionStatus.signedIn ||
        session.identity != widget.identity) {
      return;
    }
    final server = widget.identity.serverUrl;
    if (server == null) return;
    setState(() {
      _saving = true;
      _failure = null;
    });
    // The sheet can close meanwhile, and its ref with it.
    final container = ProviderScope.containerOf(context, listen: false);
    final guest = ref.read(guestCampfireProvider)!;
    try {
      // The newest boards take part, and the refresh below drops none of them.
      await finishCampfireWork(container);
      await guest.saveToAccount(
        serverUrl: server,
        userId: widget.identity.userId,
        sessionId: widget.identity.sessionId,
      );
    } on Object catch (error) {
      if (!mounted) return;
      setState(() {
        _saving = false;
        _failure = error is RelayFailure
            ? error
            : const RelayFailure(RelayErrorCode.internal);
      });
      return;
    }
    await finishCampfireWork(container);
    container.invalidate(guestProgressProvider);
    refreshCampfire(container.invalidate);
    if (!mounted ||
        ref.read(sessionControllerProvider).identity != widget.identity) {
      return;
    }
    // [_saving] stays, so the button does nothing while the sheet leaves.
    final message = AppLocalizations.of(context).guestSaved;
    Navigator.of(context).pop();
    RelaySnackbar.show(context, message: message);
  }

  @override
  Widget build(BuildContext context) {
    ref.listen(sessionControllerProvider, (before, after) {
      if (after.status != SessionStatus.signedIn ||
          after.identity != widget.identity) {
        final route = ModalRoute.of(context);
        // A sheet that is already leaving can't be removed.
        if (route != null && route.isActive) {
          Navigator.of(context).removeRoute(route);
        }
      }
    });
    final l10n = AppLocalizations.of(context);
    return PopScope(
      canPop: !_saving,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(l10n.guestSaveBody),
          const SizedBox(height: RelaySpacing.lg),
          if (widget.progress.solved > 0)
            ListTile(
              leading: const Icon(Icons.check_circle_outline),
              title: Text(l10n.guestSolvedCount(widget.progress.solved)),
            ),
          if (widget.progress.started > 0)
            ListTile(
              leading: const Icon(Icons.more_horiz),
              title: Text(l10n.guestStartedCount(widget.progress.started)),
            ),
          Text(l10n.guestSharedPhone),
          if (_failure case final failure?)
            RelayBanner(
              message: relayFailureText(l10n, failure),
              kind: RelayBannerKind.error,
            ),
          const SizedBox(height: RelaySpacing.lg),
          RelayButton(
            label: l10n.guestSave,
            loading: _saving,
            onPressed: _save,
          ),
          RelayButton(
            label: l10n.guestNotNow,
            variant: RelayButtonVariant.text,
            onPressed: _saving ? null : () => Navigator.of(context).pop(),
          ),
          Text(l10n.guestSaveLater, textAlign: TextAlign.center),
        ],
      ),
    );
  }
}
