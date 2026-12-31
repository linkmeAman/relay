import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_error_view.dart';
import '../../../../core/ui/components/relay_icon_button.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/feedback/relay_haptics.dart';
import '../../application/campfire_play_controller.dart';
import '../../application/campfire_play_state.dart';
import '../../application/campfire_providers.dart';
import '../../domain/campfire_puzzle.dart';
import '../campfire_routes.dart';
import '../widgets/campfire_actions.dart';
import '../widgets/campfire_help_sheet.dart';
import '../widgets/campfire_play_view.dart';
import '../widgets/campfire_practice_sheet.dart';
import '../widgets/campfire_solved_view.dart';

/// One Campfire puzzle: the board, and once it is solved the result.
class CampfireScreen extends ConsumerStatefulWidget {
  const CampfireScreen({
    super.key,
    required this.puzzleId,
    this.onShare,
    this.topBanner,
  });

  final String puzzleId;

  /// Shares the solved puzzle in a chat; without it the page offers none.
  final ValueChanged<String>? onShare;
  final Widget? topBanner;

  @override
  ConsumerState<CampfireScreen> createState() => _CampfireScreenState();
}

class _CampfireScreenState extends ConsumerState<CampfireScreen> {
  late final AppLifecycleListener _lifecycle;

  /// The puzzle stays today's while the page is open, also after midnight.
  late final DateTime _openedOn;

  /// Kept, because no provider can be read in [dispose].
  CampfirePlayController? _controller;
  bool _onTop = false;

  /// "How to play" is due but has not been shown yet.
  bool _helpWaits = false;

  @override
  void initState() {
    super.initState();
    _openedOn = ref.read(campfireClockProvider)();
    _lifecycle = AppLifecycleListener(onStateChange: (_) => _follow());
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    // A sheet, a question or another page over this one stops the timer.
    _onTop =
        TickerMode.valuesOf(context).enabled &&
        (ModalRoute.isCurrentOf(context) ?? true);
    _follow();
    if (_helpWaits && _onTop) {
      WidgetsBinding.instance.addPostFrameCallback((_) => _showWaitingHelp());
    }
  }

  void _follow() {
    final app = WidgetsBinding.instance.lifecycleState;
    final CampfirePlayController controller =
        _controller ?? ref.read(campfirePlayProvider(widget.puzzleId).notifier);
    _controller = controller;
    controller.setInSight(
      _onTop && (app == null || app == AppLifecycleState.resumed),
    );
  }

  @override
  void dispose() {
    _controller?.setInSight(false);
    _lifecycle.dispose();
    super.dispose();
  }

  void _changed(CampfireState? before, CampfireState now) {
    if (now is! CampfirePlay) return;
    if (before is! CampfirePlay) {
      unawaited(_helpOnFirstVisit(now));
    } else if (now.game.isSolved && !before.game.isSolved) {
      unawaited(RelayHaptics.success());
    }
  }

  Future<void> _helpOnFirstVisit(CampfirePlay play) async {
    final wanted = await ref
        .read(campfireHelpProvider.notifier)
        .isWanted(play.game);
    if (!wanted || !mounted) return;
    _helpWaits = true;
    _showWaitingHelp();
  }

  /// Under another page the help waits until this one is on top again.
  void _showWaitingHelp() {
    if (!mounted || !_helpWaits || !_onTop) return;
    _helpWaits = false;
    if (!ref.read(campfireHelpProvider)) _showHelp();
  }

  void _showHelp() {
    ref.read(campfireHelpProvider.notifier).markShown();
    unawaited(CampfireHelpSheet.show(context));
  }

  Future<void> _playAnother() async {
    final size = await CampfirePracticeSheet.show(context);
    if (size == null || !mounted) return;
    final number =
        ref.read(campfireRandomProvider).nextInt(PracticeCampfire.highest) + 1;
    context.pushReplacementNamed(
      CampfireRoutes.name,
      pathParameters: {
        CampfireRoutes.puzzleParam: PracticeCampfire(number, size).id,
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final provider = campfirePlayProvider(widget.puzzleId);
    ref.listen(provider, _changed);
    final failure = ref.watch(
      provider.select(
        (state) => state is CampfireFailed ? state.failure : null,
      ),
    );
    final loading = ref.watch(
      provider.select((state) => state is CampfireLoading),
    );
    final solved = ref.watch(
      provider.select(
        (state) =>
            state is CampfirePlay && state.game.isSolved ? state.game : null,
      ),
    );
    final help = RelayIconButton(
      icon: Icons.help_outline_rounded,
      tooltip: l10n.campfireHelp,
      onPressed: _showHelp,
    );
    if (loading || failure != null) {
      return RelayScaffold(
        title: l10n.campfireTitle,
        topBanner: widget.topBanner,
        child: failure == null
            ? RelayLoadingView(label: l10n.campfireLoading)
            : RelayErrorView(
                title: l10n.campfireLoadFailed,
                message: relayFailureText(l10n, failure),
                onRetry: relayFailureRetryable(failure)
                    ? () => ref.read(provider.notifier).reload()
                    : null,
              ),
      );
    }
    if (solved != null) {
      final onShare = widget.onShare;
      return RelayScaffold(
        key: const ValueKey('solved'),
        title: l10n.campfireTitle,
        actions: [help],
        topBanner: widget.topBanner,
        bottomBar: CampfireSolvedActions(
          onShare: onShare == null ? null : () => onShare(widget.puzzleId),
          onAnother: _playAnother,
        ),
        child: CampfireSolvedView(game: solved, today: _openedOn),
      );
    }
    return RelayScaffold(
      key: const ValueKey('board'),
      title: l10n.campfireTitle,
      actions: [help],
      topBanner: widget.topBanner,
      scroll: false,
      bottomBar: CampfireActions(widget.puzzleId),
      child: CampfirePlayView(puzzleId: widget.puzzleId, today: _openedOn),
    );
  }
}
