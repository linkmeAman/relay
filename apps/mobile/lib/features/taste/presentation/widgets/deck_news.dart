import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/introduction_controller.dart';
import 'hub_state.dart';
import 'introduction_watch.dart';

/// Says above the cards that somebody was found, or that both said yes, when
/// that happens while they are open. What was known before is no news.
class DeckNews extends ConsumerStatefulWidget {
  const DeckNews(this.topBanner, {super.key});

  /// The banner that every page of the app has there.
  final Widget? topBanner;

  @override
  ConsumerState<DeckNews> createState() => _DeckNewsState();
}

class _DeckNewsState extends ConsumerState<DeckNews> {
  /// What the person knows; null until the first answer is there.
  ({String? news})? _known;

  /// What the banner says. It changes only while the cards are at rest: the
  /// page gets another height with it, which must not happen while the
  /// introduction slides over the cards or away from them.
  String? _message;

  /// The introduction sliding over this page.
  Animation<double>? _over;

  /// Whether the introduction was opened and has not slid away completely.
  bool _covered = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final over = ModalRoute.of(context)?.secondaryAnimation;
    if (over != _over) {
      _over?.removeStatusListener(_slid);
      _over = over?..addStatusListener(_slid);
    }
    if (!(ModalRoute.isCurrentOf(context) ?? true)) {
      _covered = true;
    } else if (_covered) {
      _slid(_over?.status ?? AnimationStatus.dismissed);
    }
  }

  void _slid(AnimationStatus status) {
    if (status != AnimationStatus.dismissed) return;
    // Not in the frame in which this page comes back.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || !_covered) return;
      if (ModalRoute.isCurrentOf(context) ?? true) {
        setState(() => _covered = false);
      }
    });
  }

  @override
  void dispose() {
    _over?.removeStatusListener(_slid);
    super.dispose();
  }

  static String? _newsIn(IntroductionView view) => switch (view) {
    IntroductionOpen(:final introduction) when introduction.reply == null =>
      introduction.id,
    IntroductionMatched(:final conversationId) => conversationId,
    _ => null,
  };

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final view = ref.watch(introductionProvider);
    final news = _newsIn(view);
    if (_covered) {
      // Over the cards only the introduction opens, which tells it itself.
      _known = (news: news);
    } else if (view is! IntroductionLoading) {
      _known ??= (news: news);
      _message = news == null || news == _known?.news
          ? null
          : view is IntroductionMatched
          ? l10n.tasteBothYes(view.nickname)
          : l10n.tasteFoundTitle;
    }
    return IntroductionWatch(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          ?widget.topBanner,
          if (_message case final message?)
            Center(
              child: ConstrainedBox(
                constraints: const BoxConstraints(
                  maxWidth: RelayLayout.formWidth,
                ),
                child: Padding(
                  padding: const EdgeInsets.symmetric(
                    horizontal: RelaySpacing.lg,
                    vertical: RelaySpacing.xs,
                  ),
                  child: RelayBanner(
                    kind: RelayBannerKind.info,
                    message: message,
                    actionLabel: l10n.tasteSee,
                    onAction: () => openIntroduction(context, ref),
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}
