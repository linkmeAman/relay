import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_error_view.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_dialog.dart';
import '../../../../core/ui/components/relay_icon_button.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/feedback/relay_haptics.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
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
    this.guest = false,
    this.onSignIn,
    this.onGuestBack,
    this.onSaveGuest,
  });

  final String puzzleId;

  /// Shares the solved puzzle in a chat; without it the page offers none.
  final ValueChanged<String>? onShare;
  final Widget? topBanner;
  final bool guest;
  final VoidCallback? onSignIn;

  /// Leaves the first page of the app, which has no way back of its own.
  final VoidCallback? onGuestBack;
  final VoidCallback? onSaveGuest;

  @override
  ConsumerState<CampfireScreen> createState() => _CampfireScreenState();
}

class _CampfireScreenState extends ConsumerState<CampfireScreen> {
  /// With less height a fixed guest row would make the squares of the board
  /// smaller than ADR-079 allows, or hide some.
  static const double _roomForGuestRow = 700;

  late final AppLifecycleListener _lifecycle;

  /// The puzzle stays today's while the page is open, also after midnight.
  late final DateTime _openedOn;

  /// Kept, because no provider can be read in [dispose].
  CampfirePlayController? _controller;
  bool _onTop = false;

  /// "How to play" is due but has not been shown yet.
  bool _helpWaits = false;
  bool _clearFailed = false;
  bool _clearing = false;

  @override
  void initState() {
    super.initState();
    _openedOn = ref.read(campfireClockProvider)();
    _lifecycle = AppLifecycleListener(onStateChange: (_) => _follow());
    if (widget.guest) _askForRecoveryNotice();
  }

  @override
  void didUpdateWidget(CampfireScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.guest && !oldWidget.guest) _askForRecoveryNotice();
    if (!widget.guest && oldWidget.guest) _clearFailed = false;
  }

  void _askForRecoveryNotice() =>
      unawaited(ref.read(guestRecoveryProvider.notifier).ask());

  Future<void> _clearGuest({bool confirm = true}) async {
    final l10n = AppLocalizations.of(context);
    if (confirm &&
        !await RelayDialog.confirm(
          context,
          title: l10n.guestClearTitle,
          body: l10n.guestClearBody,
          confirmLabel: l10n.guestClear,
          cancelLabel: l10n.actionCancel,
          destructive: true,
        )) {
      return;
    }
    if (!mounted || !widget.guest || _clearing) return;
    setState(() {
      _clearing = true;
      _clearFailed = false;
    });
    // The page can close meanwhile, and its ref with it.
    final container = ProviderScope.containerOf(context, listen: false);
    final actions = ref.read(guestCampfireActionsProvider);
    var failed = false;
    try {
      await ref
          .read(campfirePlayProvider(widget.puzzleId).notifier)
          .prepareForClear();
      await actions.clear();
      // For an account that signed in meanwhile nothing changed.
      if (actions.areOpen) refreshCampfire(container.invalidate);
    } on Object {
      failed = true;
    }
    if (!mounted) return;
    final today = ref.read(campfireDailyIdProvider)();
    final current = ModalRoute.of(context)?.isCurrent ?? true;
    if (!failed && widget.guest && current && widget.puzzleId != today) {
      // [_clearing] stays: this page is leaving and its timer must not start.
      context.pushReplacementNamed(
        CampfireRoutes.name,
        pathParameters: {CampfireRoutes.puzzleParam: today},
      );
      return;
    }
    setState(() {
      _clearing = false;
      _clearFailed = failed && widget.guest;
    });
    _follow();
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
      _onTop && !_clearing && (app == null || app == AppLifecycleState.resumed),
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
      // The request fails with a store that can't be opened, and a retry can
      // open a recovered one.
      if (widget.guest) _askForRecoveryNotice();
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
    final leading = widget.onGuestBack == null
        ? null
        : IconButton(
            tooltip: MaterialLocalizations.of(context).backButtonTooltip,
            icon: const Icon(Icons.arrow_back_rounded),
            onPressed: widget.onGuestBack,
          );
    final banners = widget.guest
        ? Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              RelayBanner(
                message: l10n.guestInfo,
                kind: RelayBannerKind.info,
                actionLabel: l10n.actionSignIn,
                actionBeside: true,
                onAction: widget.onSignIn,
              ),
              if (ref.watch(guestRecoveryProvider))
                RelayBanner(
                  message: l10n.guestRecovery,
                  kind: RelayBannerKind.info,
                  actionLabel: l10n.campfireHelpDone,
                  onAction: ref.read(guestRecoveryProvider.notifier).confirm,
                ),
              if (_clearFailed)
                RelayBanner(
                  message: l10n.guestClearFailed,
                  kind: RelayBannerKind.error,
                  actionLabel: l10n.actionRetry,
                  onAction: () => _clearGuest(confirm: false),
                ),
            ],
          )
        : widget.topBanner;
    // Large text and low pages leave the puzzle no room under a fixed row.
    final height =
        MediaQuery.sizeOf(context).height -
        MediaQuery.viewPaddingOf(context).vertical;
    final scrolls =
        widget.guest &&
        (height < _roomForGuestRow ||
            MediaQuery.textScalerOf(context).scale(1) > 1.2);
    final topBanner = scrolls ? null : banners;
    Widget underBanners(Widget child) => scrolls
        ? Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              ?banners,
              const SizedBox(height: RelaySpacing.lg),
              child,
            ],
          )
        : child;
    final menu = widget.guest || widget.onSaveGuest != null
        ? PopupMenuButton<String>(
            tooltip: l10n.guestMenu,
            onSelected: (value) {
              if (value == 'help') {
                _showHelp();
              } else if (value == 'save') {
                widget.onSaveGuest?.call();
              } else {
                unawaited(_clearGuest());
              }
            },
            itemBuilder: (context) => [
              PopupMenuItem(value: 'help', child: Text(l10n.campfireHelp)),
              if (widget.guest)
                PopupMenuItem(value: 'clear', child: Text(l10n.guestClear)),
              if (widget.onSaveGuest != null)
                PopupMenuItem(value: 'save', child: Text(l10n.guestSaveMenu)),
            ],
          )
        : help;
    if (loading || failure != null || _clearing) {
      return RelayScaffold(
        title: l10n.campfireTitle,
        leading: leading,
        topBanner: topBanner,
        child: failure == null || _clearing
            ? RelayLoadingView(label: l10n.campfireLoading)
            : underBanners(
                Column(
                  children: [
                    RelayErrorView(
                      title: l10n.campfireLoadFailed,
                      message: relayFailureText(l10n, failure),
                      onRetry: widget.guest || relayFailureRetryable(failure)
                          ? () => ref.read(provider.notifier).reload()
                          : null,
                    ),
                    if (widget.guest)
                      RelayButton(
                        label: l10n.guestClear,
                        variant: RelayButtonVariant.text,
                        onPressed: _clearGuest,
                      ),
                  ],
                ),
              ),
      );
    }
    if (solved != null) {
      final onShare = widget.onShare;
      return RelayScaffold(
        key: const ValueKey('solved'),
        title: l10n.campfireTitle,
        leading: leading,
        actions: [menu],
        topBanner: topBanner,
        bottomBar: CampfireSolvedActions(
          guest: widget.guest,
          onShare: widget.guest
              ? widget.onSignIn
              : onShare == null
              ? null
              : () => onShare(widget.puzzleId),
          onAnother: _playAnother,
        ),
        child: underBanners(CampfireSolvedView(game: solved, today: _openedOn)),
      );
    }
    return RelayScaffold(
      key: const ValueKey('board'),
      title: l10n.campfireTitle,
      leading: leading,
      actions: [menu],
      topBanner: topBanner,
      scroll: false,
      bottomBar: CampfireActions(widget.puzzleId),
      child: CampfirePlayView(
        puzzleId: widget.puzzleId,
        today: _openedOn,
        header: scrolls ? banners : null,
      ),
    );
  }
}
