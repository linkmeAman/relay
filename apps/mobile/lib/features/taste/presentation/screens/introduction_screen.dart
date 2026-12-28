import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_empty_view.dart';
import '../../../../core/ui/components/relay_icon_button.dart';
import '../../../../core/ui/components/relay_report_sent_page.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/introduction_controller.dart';
import '../../application/taste_deck.dart';
import '../../application/taste_deck_controller.dart';
import '../../domain/taste_models.dart';
import '../taste_routes.dart';
import '../widgets/cards_button.dart';
import '../widgets/equal_buttons.dart';
import '../widgets/hub_found.dart';
import '../widgets/introduction_watch.dart';
import '../widgets/person_hero.dart';
import '../widgets/report_sheet.dart';
import '../widgets/says_once.dart';
import '../widgets/taste_actions.dart';
import '../widgets/taste_gate.dart';
import '../widgets/taste_journey.dart';
import '../widgets/taste_marks.dart';

/// The one open introduction, or why there is none. Nothing here depends on
/// what the other person did, until both said yes (ADR-065).
class IntroductionScreen extends ConsumerWidget {
  const IntroductionScreen({super.key, this.topBanner});

  final Widget? topBanner;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    return TasteGate<TasteMember>(
      title: l10n.tasteIntroduction,
      topBanner: topBanner,
      builder: (context, member, _) {
        Widget message(Widget child) => TasteMessagePage(
          title: l10n.tasteIntroduction,
          topBanner: topBanner,
          child: child,
        );
        final view = ref.watch(introductionProvider);
        Widget page(bool spoken) => switch (view) {
          IntroductionLoading() => message(const TasteLoadingView()),
          IntroductionFailed(:final failure) => message(
            TasteErrorView(
              failure,
              onRetry: () => ref.read(introductionProvider.notifier).reload(),
            ),
          ),
          IntroductionNone(:final reason) => message(_Nobody(reason, member)),
          IntroductionMatched(:final nickname, :final conversationId) =>
            message(
              RelayEmptyView(
                illustration: RelayIllustrationKind.success,
                liveRegion: spoken,
                title: l10n.tasteMatchTitle,
                message: l10n.tasteMatchBody(nickname),
                action: RelayButton(
                  label: l10n.tasteOpenChat,
                  size: RelayButtonSize.large,
                  onPressed: () => openMatchedChat(context, conversationId),
                ),
              ),
            ),
          IntroductionReported() => RelayReportSentPage(
            title: l10n.tasteIntroduction,
            topBanner: topBanner,
            heading: l10n.tasteReportSentTitle,
            body: l10n.tasteReportSentBody,
            lines: [
              (Icons.phone_rounded, l10n.tasteReportSentDanger),
              (Icons.schedule_rounded, l10n.tasteReportSentNext),
              (Icons.lock_open_rounded, l10n.tasteReportSentUnblock),
            ],
            actionLabel: l10n.tasteBackToMemes,
            onAction: () => context.goNamed(TasteRoutes.hubName),
          ),
          IntroductionOpen(:final introduction, :final busy) => _Open(
            introduction,
            busy: busy,
            spoken: spoken,
            topBanner: topBanner,
          ),
        };
        // The page before told what is there at first.
        final told = SaysOnce(
          news: switch (view) {
            IntroductionOpen(:final introduction) => (
              introduction.id,
              introduction.reply,
            ),
            IntroductionMatched(:final conversationId) => conversationId,
            _ => null,
          },
          read: view,
          knownAtFirst: true,
          builder: (_, spoken) => page(spoken),
        );
        // What to do in danger stays until the person leaves the page.
        return view is IntroductionReported
            ? told
            : IntroductionWatch(child: told);
      },
    );
  }
}

class _Open extends ConsumerWidget {
  const _Open(
    this.introduction, {
    required this.busy,
    required this.spoken,
    required this.topBanner,
  });

  final TasteIntroduction introduction;
  final bool busy;

  /// Whether a screen reader says by itself what happens now.
  final bool spoken;
  final Widget? topBanner;

  Future<void> _reply(
    BuildContext context,
    WidgetRef ref,
    IntroductionReply reply,
  ) async {
    final result = await ref
        .read(introductionProvider.notifier)
        .reply(introduction.id, reply);
    if (context.mounted) showTasteFailure(context, result);
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    // Large words would hide one of the buttons, so they stand in the page.
    final large = TasteJourney.stacks(context);
    ButtonSpec button(IntroductionReply reply, String label) => (
      label: label,
      chosen: introduction.reply == reply,
      onPressed: busy ? null : () => _reply(context, ref, reply),
    );
    final report = busy
        ? null
        : () => reportIntroduction(
            context,
            (reason) => ref
                .read(introductionProvider.notifier)
                .report(introduction.id, reason),
          );
    final change = Text(
      l10n.tasteIntroChange,
      textAlign: large ? TextAlign.start : TextAlign.center,
      style: Theme.of(context).textTheme.bodySmall
          ?.copyWith(color: Theme.of(context).colorScheme.onSurfaceVariant),
    );
    return RelayScaffold(
      title: introduction.nickname,
      topBanner: topBanner,
      actions: [
        // The row that explains it can be below the edge of a small phone.
        RelayIconButton(
          icon: Icons.flag_rounded,
          tooltip: l10n.tasteReport,
          onPressed: report,
        ),
      ],
      bottomBar: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          EqualButtons(
            no: button(IntroductionReply.notNow, l10n.tasteNotNow),
            yes: button(IntroductionReply.interested, l10n.tasteInterested),
          ),
          if (!large) ...[const SizedBox(height: RelaySpacing.sm), change],
        ],
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          PersonHero(introduction),
          if (introduction.shared.isNotEmpty) ...[
            const SizedBox(height: RelaySpacing.lg),
            _Shared(introduction.shared),
          ],
          const SizedBox(height: RelaySpacing.md),
          _WhatHappens(introduction, spoken: spoken),
          if (large) ...[
            const SizedBox(height: RelaySpacing.md),
            change,
            const SizedBox(height: RelaySpacing.md),
            OpenUntil(
              introduction,
              color: Theme.of(context).colorScheme.onSurface,
            ),
          ],
          const SizedBox(height: RelaySpacing.xl),
          RelaySection(
            children: [
              RelaySettingsRow(
                icon: Icons.flag_rounded,
                title: l10n.tasteReport,
                subtitle: l10n.tasteReportHelp,
                destructive: true,
                chevron: true,
                onTap: report,
              ),
            ],
          ),
        ],
      ),
    );
  }
}

/// The memes both like, at most three side by side.
class _Shared extends StatelessWidget {
  const _Shared(this.cards);

  final List<TasteCard> cards;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      Semantics(
        header: true,
        child: Text(
          AppLocalizations.of(context).tasteBothLike,
          style: Theme.of(context).textTheme.titleLarge,
        ),
      ),
      const SizedBox(height: RelaySpacing.sm),
      SharedMemes(cards),
    ],
  );
}

/// What an answer leads to: before it, and after the one that was given. It
/// knows only the own answer (ADR-065).
class _WhatHappens extends StatelessWidget {
  const _WhatHappens(this.introduction, {required this.spoken});

  final TasteIntroduction introduction;

  /// Whether a screen reader says it by itself.
  final bool spoken;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final text = Theme.of(context).textTheme;
    final (icon, title, body) = switch (introduction.reply) {
      null => (Icons.lock_rounded, null, l10n.tasteIntroBefore),
      IntroductionReply.interested => (
        Icons.check_circle_rounded,
        l10n.tasteIntroYesTitle,
        l10n.tasteIntroYesBody(introduction.nickname),
      ),
      IntroductionReply.notNow => (
        Icons.schedule_rounded,
        null,
        l10n.tasteNotNowDone,
      ),
    };
    return Semantics(
      container: true,
      liveRegion: spoken,
      child: RelaySection(
        children: [
          Padding(
            padding: const EdgeInsets.all(RelaySpacing.md),
            child: Row(
              children: [
                TasteTile.icon(icon),
                const SizedBox(width: RelaySpacing.md),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      if (title != null) Text(title, style: text.titleMedium),
                      Text(body, style: text.bodyMedium),
                    ],
                  ),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _Nobody extends ConsumerWidget {
  const _Nobody(this.reason, this.member);

  final NoIntroduction reason;
  final TasteMember member;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final deck = switch (reason) {
      NoIntroduction.switchedOff => null,
      _ => switch (ref.watch(tasteDeckProvider(member.membership.deckKey))) {
        final TasteDeck deck => deck,
        _ => null,
      },
    };
    // The server may not have the latest answers yet; the phone has.
    final missing = neededAnswers - (deck?.answered ?? member.answered);
    final (title, message) = switch (reason) {
      NoIntroduction.switchedOff when member.membership.paused => (
        l10n.tastePausedTitle,
        l10n.tastePausedBody,
      ),
      NoIntroduction.switchedOff => (
        l10n.tasteSwitchedOffTitle,
        l10n.tasteSwitchedOffBody,
      ),
      NoIntroduction.notEnoughAnswers when missing > 0 => (
        l10n.tasteNotEnoughTitle,
        l10n.tasteNotEnoughBody(missing),
      ),
      _ => (l10n.tasteWaitingTitle, l10n.tasteWaitingBody),
    };
    return RelayEmptyView(
      illustration: RelayIllustrationKind.handoff,
      title: title,
      message: message,
      // In place of this page, which is out of date afterwards.
      action: reason == NoIntroduction.switchedOff
          ? RelayButton(
              label: l10n.tasteSettings,
              size: RelayButtonSize.large,
              onPressed: () =>
                  context.pushReplacementNamed(TasteRoutes.settingsName),
            )
          // Somebody who is asked for more answers always gets to the cards.
          : CardsButton(missing > 0 ? null : deck, replaces: true),
    );
  }
}
