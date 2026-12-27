import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_empty_view.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/formatting/relay_timestamp_label.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/introduction_controller.dart';
import '../../application/taste_deck.dart';
import '../../application/taste_deck_controller.dart';
import '../../domain/taste_models.dart';
import '../taste_routes.dart';
import '../widgets/equal_buttons.dart';
import '../widgets/taste_actions.dart';
import '../widgets/taste_gate.dart';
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
          IntroductionReported() => message(
            RelayEmptyView(
              illustration: RelayIllustrationKind.success,
              title: l10n.tasteReportSentTitle,
              message: l10n.tasteReportSentBody,
              action: RelayButton(
                label: l10n.tasteBackToMemes,
                size: RelayButtonSize.large,
                onPressed: () => context.goNamed(TasteRoutes.hubName),
              ),
            ),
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
    final theme = Theme.of(context);
    final locale = Localizations.localeOf(context);
    final closesAt = introduction.closesAt;
    final quiet = theme.textTheme.bodyMedium?.copyWith(
      color: theme.colorScheme.onSurfaceVariant,
    );
    ButtonSpec button(IntroductionReply reply, String label, IconData icon) => (
      label: label,
      icon: icon,
      chosen: introduction.reply == reply,
      onPressed: busy ? null : () => _reply(context, ref, reply),
    );
    return RelayScaffold(
      title: l10n.tasteIntroduction,
      topBanner: topBanner,
      bottomBar: EqualButtons(
        no: button(
          IntroductionReply.notNow,
          l10n.tasteNotNow,
          Icons.schedule_rounded,
        ),
        yes: button(
          IntroductionReply.interested,
          l10n.tasteInterested,
          Icons.waving_hand_rounded,
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Semantics(
            header: true,
            child: Text(
              introduction.nickname,
              style: theme.textTheme.headlineMedium,
            ),
          ),
          const SizedBox(height: RelaySpacing.xs),
          Text(
            l10n.tasteClosesAt(
              relayFullDateLabel(closesAt, locale: locale),
              relayClockLabel(
                closesAt,
                locale: locale,
                use24HourFormat: MediaQuery.alwaysUse24HourFormatOf(context),
              ),
            ),
            style: quiet,
          ),
          if (introduction.shared.isNotEmpty) ...[
            const SizedBox(height: RelaySpacing.lg),
            RelaySection(
              title: l10n.tasteBothLike,
              children: [
                for (final card in introduction.shared.take(3)) CardRow(card),
              ],
            ),
          ],
          const SizedBox(height: RelaySpacing.lg),
          if (introduction.reply case final reply?) ...[
            RelayBanner(
              message: switch (reply) {
                IntroductionReply.interested => l10n.tasteInterestedDone,
                IntroductionReply.notNow => l10n.tasteNotNowDone,
              },
              kind: RelayBannerKind.info,
            ),
            const SizedBox(height: RelaySpacing.md),
          ],
          Text(l10n.tasteOnlyIfBoth, textAlign: TextAlign.center, style: quiet),
          const SizedBox(height: RelaySpacing.xl),
          RelaySection(
            children: [
              RelaySettingsRow(
                icon: Icons.flag_rounded,
                title: l10n.tasteReport,
                subtitle: l10n.tasteReportHelp,
                destructive: true,
                chevron: true,
                onTap: busy
                    ? null
                    : () => reportIntroduction(
                        context,
                        (reason) => ref
                            .read(introductionProvider.notifier)
                            .report(introduction.id, reason),
                      ),
              ),
            ],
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
    var missing = 0;
    if (reason == NoIntroduction.notEnoughAnswers) {
      // The server may not have the latest answers yet; the phone has.
      final deck = ref.watch(tasteDeckProvider(member.membership.deckKey));
      missing =
          neededAnswers - (deck is TasteDeck ? deck.answered : member.answered);
    }
    final (title, message, action) = switch (reason) {
      NoIntroduction.switchedOff when member.membership.paused => (
        l10n.tastePausedTitle,
        l10n.tastePausedBody,
        (l10n.tasteSettings, TasteRoutes.settingsName),
      ),
      NoIntroduction.switchedOff => (
        l10n.tasteSwitchedOffTitle,
        l10n.tasteSwitchedOffBody,
        (l10n.tasteSettings, TasteRoutes.settingsName),
      ),
      NoIntroduction.notEnoughAnswers when missing > 0 => (
        l10n.tasteNotEnoughTitle,
        l10n.tasteNotEnoughBody(missing),
        (l10n.tasteDeckOpen, TasteRoutes.deckName),
      ),
      _ => (l10n.tasteWaitingTitle, l10n.tasteWaitingBody, null),
    };
    return RelayEmptyView(
      illustration: RelayIllustrationKind.handoff,
      title: title,
      message: message,
      action: action == null
          ? null
          : RelayButton(
              label: action.$1,
              // In place of this page, which is out of date afterwards.
              onPressed: () => context.pushReplacementNamed(action.$2),
            ),
    );
  }
}
