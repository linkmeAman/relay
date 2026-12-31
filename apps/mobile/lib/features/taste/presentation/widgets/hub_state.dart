import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/navigation/push_once.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/introduction_controller.dart';
import '../../application/taste_deck.dart';
import '../../domain/taste_models.dart';
import '../taste_routes.dart';
import 'cards_button.dart';
import 'hub_found.dart';
import 'says_once.dart';
import 'taste_actions.dart';
import 'taste_gate.dart';
import 'taste_hero.dart';
import 'taste_journey.dart';

/// Where a member is, what comes next, and the button for it.
class HubState extends ConsumerWidget {
  const HubState({
    super.key,
    required this.member,
    required this.deck,
    required this.answered,
  });

  final TasteMember member;

  /// Null while it loads, or when that failed.
  final TasteDeck? deck;
  final int answered;

  /// Whether nobody is introduced now, by this person's own choice.
  static bool isStopped(TasteMembership membership) =>
      membership.paused || !membership.introductions;

  /// Whether we look for somebody now or will do so once there are enough
  /// answers. Only then a page may say that somebody can turn up.
  static bool canFind(
    TasteMembership membership,
    IntroductionView introduction,
  ) =>
      !isStopped(membership) &&
      (introduction is IntroductionNone ||
          introduction is IntroductionReported);

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final view = ref.watch(introductionProvider);
    return SaysOnce(
      news: switch (view) {
        IntroductionMatched(:final conversationId) => conversationId,
        IntroductionOpen(:final introduction)
            when introduction.reply == null && !isStopped(member.membership) =>
          introduction.id,
        _ => null,
      },
      read: view,
      // This page starts with loading, unless another one has the answer.
      knownAtFirst: true,
      builder: (context, spoken) => _build(context, ref, view, spoken),
    );
  }

  Widget _build(
    BuildContext context,
    WidgetRef ref,
    IntroductionView introduction,
    bool spoken,
  ) {
    final l10n = AppLocalizations.of(context);
    final stopped = _stopped(context, l10n);
    // The way to a chat stays, whatever is switched off afterwards.
    if (introduction case IntroductionMatched(
      :final nickname,
      :final conversationId,
    )) {
      return _Blocks(step: stopped == null ? 3 : null, [
        TasteHero(
          icon: Icons.chat_bubble_rounded,
          title: l10n.tasteBothYes(nickname),
          body: l10n.tasteBothYesBody,
          person: true,
          spoken: spoken,
        ),
        _button(
          l10n.tasteOpenChat,
          () => openMatchedChat(context, conversationId),
        ),
        if (stopped case (_, final title, final body, final button))
          _Aside(title: title, body: body, button: button),
      ]);
    }
    if (stopped case (final icon, final title, final body, final button)) {
      return _Blocks([
        TasteHero(icon: icon, title: title, body: body),
        _button(button, () => pushOnce(context, TasteRoutes.settingsName)),
      ]);
    }
    if (introduction case IntroductionOpen(:final introduction)) {
      final nickname = introduction.nickname;
      return _Blocks(step: 3, [
        switch (introduction.reply) {
          null => HubFound(introduction, spoken: spoken),
          IntroductionReply.interested => TasteHero(
            icon: Icons.check_circle_rounded,
            title: l10n.tasteSaidYes(nickname),
            body: l10n.tasteSaidYesBody(nickname),
            person: true,
          ),
          IntroductionReply.notNow => TasteHero(
            icon: Icons.schedule_rounded,
            title: l10n.tasteNextNoTitle,
            body: l10n.tasteNextNoBody,
            person: true,
          ),
        },
        // Nothing has to be done after an answer, so this is no main button.
        if (introduction.reply != null)
          _button(
            l10n.tasteSeeAgain(nickname),
            () => openIntroduction(context, ref),
            variant: RelayButtonVariant.outlined,
          ),
      ]);
    }
    if (answered < neededAnswers) {
      return _Blocks(step: 1, [
        TasteHero(
          icon: Icons.style_rounded,
          title: l10n.tasteNextSortTitle,
          body: l10n.tasteNextSortBody(neededAnswers, answered),
        ),
        CardsButton(deck),
      ]);
    }
    return switch (introduction) {
      IntroductionFailed(:final failure) => TasteErrorView(
        failure,
        onRetry: () => ref.read(introductionProvider.notifier).reload(),
      ),
      IntroductionNone() || IntroductionReported() => _Blocks(step: 2, [
        TasteHero(
          icon: Icons.search_rounded,
          title: l10n.tasteNextWaitTitle,
          body: l10n.tasteNextWaitBody,
        ),
      ]),
      _ => const TasteLoadingView(),
    };
  }

  /// Why nobody is introduced now although this person joined.
  (IconData, String, String, String)? _stopped(
    BuildContext context,
    AppLocalizations l10n,
  ) => member.membership.paused
      ? (
          Icons.pause_circle_rounded,
          l10n.tasteNextPausedTitle,
          l10n.tasteNextPausedBody,
          l10n.tasteNextSettings,
        )
      : !member.membership.introductions
      ? (
          Icons.person_off_rounded,
          l10n.tasteNextOffTitle,
          l10n.tasteNextOffBody,
          l10n.tasteNextSwitch,
        )
      : null;

  Widget _button(
    String label,
    VoidCallback onPressed, {
    RelayButtonVariant variant = RelayButtonVariant.primary,
  }) => RelayButton(
    label: label,
    variant: variant,
    size: RelayButtonSize.large,
    expand: true,
    onPressed: onPressed,
  );
}

/// Opens the introduction. The first page keeps it, so it is read again; else
/// it would open out of date.
void openIntroduction(BuildContext context, WidgetRef ref) {
  ref.read(introductionProvider.notifier).refresh();
  pushOnce(context, TasteRoutes.introductionName);
}

/// The blocks below each other, with the journey at [step] above them, or
/// after them when it needs much room.
class _Blocks extends StatelessWidget {
  const _Blocks(this.children, {this.step});

  final List<Widget> children;
  final int? step;

  @override
  Widget build(BuildContext context) {
    final step = this.step;
    final below = TasteJourney.stacks(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: RelaySpacing.lg,
      children: [
        if (step != null && !below) TasteJourney(step),
        ...children,
        if (step != null && below) TasteJourney(step),
      ],
    );
  }
}

/// What else holds, quieter than the hero.
class _Aside extends StatelessWidget {
  const _Aside({required this.title, required this.body, required this.button});

  final String title;
  final String body;
  final String button;

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    return RelaySection(
      children: [
        Padding(
          padding: const EdgeInsets.all(RelaySpacing.lg),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Semantics(
                header: true,
                child: Text(title, style: text.titleLarge),
              ),
              const SizedBox(height: RelaySpacing.xs),
              Text(body, style: text.bodyLarge),
              const SizedBox(height: RelaySpacing.md),
              RelayButton(
                label: button,
                variant: RelayButtonVariant.outlined,
                expand: true,
                onPressed: () => pushOnce(context, TasteRoutes.settingsName),
              ),
            ],
          ),
        ),
      ],
    );
  }
}
