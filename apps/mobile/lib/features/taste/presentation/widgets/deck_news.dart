import 'package:flutter/foundation.dart';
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
  const DeckNews(this.topBanner, {super.key, this.quiet = false, this.hold});

  /// The banner that every page of the app has there.
  final Widget? topBanner;

  /// True while the after-20 page is open and shows the news itself.
  final bool quiet;

  /// True while a finger is on the page or a card flies, so the banner waits
  /// to appear or go until both have ended.
  final ValueListenable<bool>? hold;

  @override
  ConsumerState<DeckNews> createState() => _DeckNewsState();
}

class _DeckNewsState extends ConsumerState<DeckNews> {
  /// What the person knows; null until the first answer is there.
  ({String? news})? _known;

  /// What the banner says.
  String? _message;

  @override
  void initState() {
    super.initState();
    widget.hold?.addListener(_onHold);
  }

  @override
  void didUpdateWidget(DeckNews oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.hold != widget.hold) {
      oldWidget.hold?.removeListener(_onHold);
      widget.hold?.addListener(_onHold);
    }
  }

  @override
  void dispose() {
    widget.hold?.removeListener(_onHold);
    super.dispose();
  }

  void _onHold() {
    if (mounted && !(widget.hold?.value ?? false)) setState(() {});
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
    final covered = !(ModalRoute.isCurrentOf(context) ?? true);
    final held = widget.hold?.value ?? false;
    if (covered || widget.quiet) {
      // Over the cards only the introduction opens, which tells it itself.
      // On the after-20 page, that page shows the news itself.
      _known = (news: news);
      _message = null;
    } else if (!held && view is! IntroductionLoading) {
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
