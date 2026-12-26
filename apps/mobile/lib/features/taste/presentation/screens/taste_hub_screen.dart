import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_bottom_inset.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_size.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/introduction_controller.dart';
import '../../application/taste_access_controller.dart';
import '../../application/taste_deck.dart';
import '../../application/taste_deck_controller.dart';
import '../../application/taste_result.dart';
import '../../domain/taste_models.dart';
import '../taste_routes.dart';
import '../widgets/taste_actions.dart';
import '../widgets/taste_gate.dart';
import '../widgets/taste_picture.dart';

/// The first screen of Memes (ADR-066): why it is closed, the way in, or for a
/// member its places.
class TasteHubScreen extends ConsumerWidget {
  const TasteHubScreen({super.key, this.topBanner});

  final Widget? topBanner;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    return TasteGate<TasteAccess>(
      title: l10n.tasteTitle,
      topBanner: topBanner,
      builder: (context, access, changing) => RelayScaffold(
        title: l10n.tasteTitle,
        topBanner: topBanner,
        scroll: false,
        scrollBehindBottom: true,
        child: RefreshIndicator(
          onRefresh: () => _refresh(context, ref),
          child: LayoutBuilder(
            builder: (context, constraints) => ListView(
              key: const PageStorageKey('memes-hub'),
              physics: const AlwaysScrollableScrollPhysics(),
              padding: EdgeInsets.fromLTRB(
                RelaySpacing.xl,
                RelaySpacing.lg,
                RelaySpacing.xl,
                RelaySpacing.lg + relayBottomScrollPadding(context),
              ),
              children: [
                Center(
                  child: ConstrainedBox(
                    constraints: const BoxConstraints(
                      maxWidth: RelayLayout.formWidth,
                    ),
                    child: switch (access) {
                      final TasteUnavailable access => _Unavailable(
                        access,
                        changing: changing,
                      ),
                      TasteRefused() => RelayBanner(
                        message: l10n.tasteRefused,
                        kind: RelayBannerKind.info,
                      ),
                      TasteNewcomer() => const _Newcomer(),
                      TasteMember() => _Places(
                        access,
                        room:
                            constraints.maxHeight -
                            relayBottomScrollPadding(context),
                      ),
                    },
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }

  /// The access comes first: only for somebody who still is a member anything
  /// else is read. The introduction follows by itself.
  Future<void> _refresh(BuildContext context, WidgetRef ref) async {
    final failure = await ref.read(tasteAccessProvider.notifier).refresh();
    if (!context.mounted) return;
    if (failure != null) return showTasteFailure(context, TasteFailed(failure));
    if (ref.read(tasteAccessProvider) case TasteAccessReady(
      access: TasteMember(:final membership),
    )) {
      await ref.read(tasteDeckProvider(membership.deckKey).notifier).refresh();
    }
  }
}

/// The area is closed to this person. What they left in it they can still
/// delete, and an open introduction report; nothing else (ADR-069).
class _Unavailable extends ConsumerWidget {
  const _Unavailable(this.access, {required this.changing});

  final TasteUnavailable access;
  final bool changing;

  Future<void> _report(
    BuildContext context,
    WidgetRef ref,
    String introductionId,
  ) async {
    final app = Navigator.of(context, rootNavigator: true).context;
    final result = await reportIntroduction(
      context,
      (reason) =>
          ref.read(tasteAccessProvider.notifier).report(introductionId, reason),
    );
    if (result is TasteDone && app.mounted) {
      RelaySnackbar.show(
        app,
        message: AppLocalizations.of(app).tasteReportDone,
      );
    }
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final TasteUnavailable(:leaveId, :introductionId, :retry) = access;
    List<Widget> offer(String text, String label, VoidCallback onPressed) => [
      const SizedBox(height: RelaySpacing.xl),
      Text(text, style: Theme.of(context).textTheme.bodyLarge),
      const SizedBox(height: RelaySpacing.lg),
      RelayButton(
        label: label,
        variant: RelayButtonVariant.outlined,
        expand: true,
        onPressed: changing ? null : onPressed,
      ),
    ];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        RelayBanner(message: l10n.tasteUnavailable, kind: RelayBannerKind.info),
        if (retry) ...[
          const SizedBox(height: RelaySpacing.lg),
          RelayButton(
            label: l10n.actionRetry,
            expand: true,
            onPressed: changing
                ? null
                : () => ref.read(tasteAccessProvider.notifier).refresh(),
          ),
        ],
        if (introductionId != null)
          ...offer(
            l10n.tasteUnavailableIntroduction,
            l10n.tasteReport,
            () => _report(context, ref, introductionId),
          ),
        if (leaveId != null)
          ...offer(
            l10n.tasteUnavailableData,
            l10n.tasteLeave,
            () => leaveTaste(context, ref, leaveId),
          ),
      ],
    );
  }
}

class _Newcomer extends StatelessWidget {
  const _Newcomer();

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final theme = Theme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Semantics(
          header: true,
          child: Text(
            l10n.tasteHeadline,
            style: theme.textTheme.headlineMedium,
          ),
        ),
        const SizedBox(height: RelaySpacing.md),
        for (final line in [
          l10n.tasteHowOne,
          l10n.tasteHowTwo,
          l10n.tasteHowThree,
        ]) ...[
          Text(line, style: theme.textTheme.bodyLarge),
          const SizedBox(height: RelaySpacing.sm),
        ],
        const SizedBox(height: RelaySpacing.lg),
        const Center(
          child: RelayIllustration(kind: RelayIllustrationKind.handoff),
        ),
        const SizedBox(height: RelaySpacing.xl),
        RelayButton(
          label: l10n.tasteJoinStart,
          size: RelayButtonSize.large,
          expand: true,
          onPressed: () => context.pushNamed(TasteRoutes.joinName),
        ),
      ],
    );
  }
}

class _Places extends ConsumerWidget {
  const _Places(this.member, {required this.room});

  final TasteMember member;

  /// Height of the page: the card and the button under it fit together.
  final double room;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final deck = switch (ref.watch(
      tasteDeckProvider(member.membership.deckKey),
    )) {
      final TasteDeck deck => deck,
      _ => null,
    };
    final answered = deck?.answered ?? member.answered;
    final introduction = ref.watch(introductionProvider);
    // The card above has the same button while sorting is the next step.
    final cardOpensDeck =
        !member.membership.paused &&
        member.membership.introductions &&
        switch (introduction) {
          IntroductionMatched() || IntroductionOpen() => false,
          IntroductionNone() || IntroductionReported() => true,
          _ => answered < neededAnswers,
        };
    RelaySettingsRow row(IconData icon, String title, String name) =>
        RelaySettingsRow(
          icon: icon,
          title: title,
          chevron: true,
          onTap: () {
            // This page keeps the introduction, so it would open out of date.
            if (name == TasteRoutes.introductionName) {
              ref.read(introductionProvider.notifier).refresh();
            }
            context.pushNamed(name);
          },
        );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _Next(member: member, answered: answered),
        const SizedBox(height: RelaySpacing.xl),
        if (deck?.current case final card?) ...[
          SizedBox(height: _previewHeight(context), child: _Preview(card)),
          const SizedBox(height: RelaySpacing.md),
        ],
        if (!cardOpensDeck)
          RelayButton(
            label: l10n.tasteDeckOpen,
            size: RelayButtonSize.large,
            variant: RelayButtonVariant.tonal,
            expand: true,
            onPressed: () => context.pushNamed(TasteRoutes.deckName),
          ),
        if (deck != null) ...[
          const SizedBox(height: RelaySpacing.sm),
          Text(l10n.tasteCardsLeft(deck.open.length)),
        ],
        const SizedBox(height: RelaySpacing.lg),
        RelaySection(
          children: [
            row(
              Icons.waving_hand_rounded,
              l10n.tasteIntroduction,
              TasteRoutes.introductionName,
            ),
            row(Icons.favorite_rounded, l10n.tasteYours, TasteRoutes.yoursName),
            row(
              Icons.tune_rounded,
              l10n.tasteSettings,
              TasteRoutes.settingsName,
            ),
          ],
        ),
      ],
    );
  }

  double _previewHeight(BuildContext context) {
    final button = math.max(
      RelaySize.buttonLarge,
      MediaQuery.textScalerOf(context).scale(RelaySize.buttonLarge),
    );
    final left = room - 2 * RelaySpacing.lg - RelaySpacing.md - button;
    return math.max(
      RelaySize.illustrationCompact,
      math.min(left, math.max(220, MediaQuery.sizeOf(context).height * 0.45)),
    );
  }
}

class _Next extends ConsumerWidget {
  const _Next({required this.member, required this.answered});

  final TasteMember member;
  final int answered;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l = AppLocalizations.of(context);
    final introduction = ref.watch(introductionProvider);
    final stopped = member.membership.paused
        ? _NextCard(
            l.tasteNextPausedTitle,
            l.tasteNextPausedBody,
            l.tasteNextSettings,
            TasteRoutes.settingsName,
          )
        : !member.membership.introductions
        ? _NextCard(
            l.tasteNextOffTitle,
            l.tasteNextOffBody,
            l.tasteNextSwitch,
            TasteRoutes.settingsName,
          )
        : null;
    // The way to a chat stays, whatever is switched off afterwards.
    if (introduction case IntroductionMatched(
      :final nickname,
      :final conversationId,
    )) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (stopped != null) ...[
            stopped,
            const SizedBox(height: RelaySpacing.lg),
          ],
          _Match(nickname, conversationId),
        ],
      );
    }
    if (stopped != null) return stopped;
    if (introduction case IntroductionOpen(:final introduction)) {
      final (title, body) = switch (introduction.reply) {
        null => (l.tasteNextMeetTitle, l.tasteNextMeetBody),
        IntroductionReply.interested => (
          l.tasteNextYesTitle,
          l.tasteNextYesBody,
        ),
        IntroductionReply.notNow => (l.tasteNextNoTitle, l.tasteNextNoBody),
      };
      return _NextCard(
        title,
        body,
        l.tasteNextSee,
        TasteRoutes.introductionName,
      );
    }
    if (answered < neededAnswers) {
      return _NextCard(
        l.tasteNextSortTitle,
        l.tasteNextSortBody(neededAnswers, answered),
        l.tasteDeckOpen,
        TasteRoutes.deckName,
      );
    }
    if (introduction is IntroductionNone ||
        introduction is IntroductionReported) {
      return _NextCard(
        l.tasteNextWaitTitle,
        l.tasteNextWaitBody,
        l.tasteDeckOpen,
        TasteRoutes.deckName,
      );
    }
    if (introduction case IntroductionFailed(:final failure)) {
      return TasteErrorView(
        failure,
        onRetry: () => ref.read(introductionProvider.notifier).reload(),
      );
    }
    return const TasteLoadingView();
  }
}

class _NextCard extends ConsumerWidget {
  const _NextCard(this.title, this.body, this.label, this.route);
  final String title;
  final String body;
  final String label;
  final String route;

  @override
  Widget build(BuildContext context, WidgetRef ref) => Card(
    child: Padding(
      padding: const EdgeInsets.all(RelaySpacing.lg),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Semantics(
            header: true,
            child: Text(title, style: Theme.of(context).textTheme.titleLarge),
          ),
          const SizedBox(height: RelaySpacing.xs),
          Text(body, style: Theme.of(context).textTheme.bodyLarge),
          const SizedBox(height: RelaySpacing.md),
          RelayButton(
            label: label,
            expand: true,
            onPressed: () {
              if (route == TasteRoutes.introductionName) {
                ref.read(introductionProvider.notifier).refresh();
              }
              context.pushNamed(route);
            },
          ),
        ],
      ),
    ),
  );
}

/// Both said yes: the way to the chat.
class _Match extends StatelessWidget {
  const _Match(this.nickname, this.conversationId);

  final String nickname;
  final String conversationId;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final text = Theme.of(context).textTheme;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Semantics(
          header: true,
          child: Text(l10n.tasteMatchTitle, style: text.titleLarge),
        ),
        const SizedBox(height: RelaySpacing.xs),
        Text(l10n.tasteMatchBody(nickname), style: text.bodyLarge),
        const SizedBox(height: RelaySpacing.md),
        RelayButton(
          label: l10n.tasteOpenChat,
          variant: RelayButtonVariant.tonal,
          expand: true,
          onPressed: () => openMatchedChat(context, conversationId),
        ),
      ],
    );
  }
}

/// The card on top, with the edge of another one behind it.
class _Preview extends StatelessWidget {
  const _Preview(this.card);

  final TasteCard card;

  @override
  Widget build(BuildContext context) => Stack(
    fit: StackFit.expand,
    children: [
      Padding(
        padding: const EdgeInsets.only(
          left: RelaySpacing.lg,
          right: RelaySpacing.lg,
          bottom: RelaySpacing.sm,
        ),
        child: DecoratedBox(
          decoration: BoxDecoration(
            color: Theme.of(context).colorScheme.surfaceContainerHighest,
            borderRadius: BorderRadius.circular(RelayRadius.md),
          ),
        ),
      ),
      Padding(
        padding: const EdgeInsets.only(top: RelaySpacing.sm),
        child: Semantics(
          label: AppLocalizations.of(context)
              .tasteReadPicture(card.description),
          excludeSemantics: true,
          child: IgnorePointer(child: CardFace(card)),
        ),
      ),
    ],
  );
}
