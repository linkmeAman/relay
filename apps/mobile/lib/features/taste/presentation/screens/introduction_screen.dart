import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_empty_view.dart';
import '../../../../core/ui/components/relay_icon_button.dart';
import '../../../../core/ui/components/relay_report_sent_page.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/introduction_controller.dart';
import '../../application/taste_deck.dart';
import '../../application/taste_deck_controller.dart';
import '../../domain/taste_models.dart';
import '../taste_routes.dart';
import '../widgets/cards_button.dart';
import '../widgets/equal_buttons.dart';
import '../widgets/person_hero.dart';
import '../widgets/report_sheet.dart';
import '../widgets/taste_actions.dart';
import '../widgets/taste_gate.dart';
import '../widgets/taste_journey.dart';
import '../widgets/taste_picture.dart';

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
        return switch (ref.watch(introductionProvider)) {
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
            topBanner: topBanner,
          ),
        };
      },
    );
  }
}

class _Open extends ConsumerWidget {
  const _Open(this.introduction, {required this.busy, required this.topBanner});

  final TasteIntroduction introduction;
  final bool busy;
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
    ButtonSpec button(
      IntroductionReply reply,
      String label,
      String means,
      IconData icon,
    ) => (
      label: label,
      explanation: large ? null : means,
      icon: icon,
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
    return RelayScaffold(
      title: l10n.tasteIntroduction,
      topBanner: topBanner,
      actions: [
        // The row that explains it can be below the edge of a small phone.
        RelayIconButton(
          icon: Icons.flag_rounded,
          tooltip: l10n.tasteReport,
          onPressed: report,
        ),
      ],
      bottomBar: EqualButtons(
        no: button(
          IntroductionReply.notNow,
          l10n.tasteNotNow,
          l10n.tasteNotNowMeans,
          Icons.schedule_rounded,
        ),
        yes: button(
          IntroductionReply.interested,
          l10n.tasteInterested,
          l10n.tasteInterestedMeans,
          Icons.waving_hand_rounded,
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          // Stacked steps would push the shared memes behind the answers.
          if (!large) ...[
            const TasteJourney(3),
            const SizedBox(height: RelaySpacing.lg),
          ],
          PersonHero(introduction),
          if (introduction.shared.isNotEmpty) ...[
            const SizedBox(height: RelaySpacing.lg),
            _Shared(introduction.shared),
          ],
          const SizedBox(height: RelaySpacing.lg),
          if (large) ...[
            OpenUntil(
              introduction,
              color: Theme.of(context).colorScheme.onSurface,
            ),
            const SizedBox(height: RelaySpacing.md),
          ],
          if (introduction.reply case final reply?) ...[
            RelayBanner(
              message: switch (reply) {
                IntroductionReply.interested => l10n.tasteInterestedDone,
                IntroductionReply.notNow => l10n.tasteNotNowDone,
              },
              kind: RelayBannerKind.success,
            ),
            const SizedBox(height: RelaySpacing.md),
          ],
          const _OnlyIfBoth(),
          if (large) ...[
            const SizedBox(height: RelaySpacing.lg),
            _Means(l10n.tasteInterested, l10n.tasteInterestedMeans),
            const SizedBox(height: RelaySpacing.sm),
            _Means(l10n.tasteNotNow, l10n.tasteNotNowMeans),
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
      Row(
        children: [
          for (final (i, card) in cards.take(3).indexed) ...[
            if (i > 0) const SizedBox(width: RelaySpacing.sm),
            Expanded(child: CardTile(card)),
          ],
        ],
      ),
    ],
  );
}

/// The promise that keeps an answer without risk.
class _OnlyIfBoth extends StatelessWidget {
  const _OnlyIfBoth();

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colour = theme.colorScheme.onSurfaceVariant;
    return Row(
      children: [
        Icon(Icons.lock_rounded, size: RelaySize.iconDense, color: colour),
        const SizedBox(width: RelaySpacing.sm),
        Expanded(
          child: Text(
            AppLocalizations.of(context).tasteOnlyIfBoth,
            style: theme.textTheme.bodyMedium?.copyWith(color: colour),
          ),
        ),
      ],
    );
  }
}

/// What an answer leads to, where the button has no room for it.
class _Means extends StatelessWidget {
  const _Means(this.answer, this.means);

  final String answer;
  final String means;

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    return MergeSemantics(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(answer, style: text.titleSmall),
          Text(means, style: text.bodyMedium),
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
