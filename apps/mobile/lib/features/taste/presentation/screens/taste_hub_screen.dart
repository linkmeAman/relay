import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/brand/relay_illustration.dart';
import '../../../../core/ui/components/relay_bottom_inset.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_icon_button.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_section.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/navigation/push_once.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/introduction_controller.dart';
import '../../application/taste_access_controller.dart';
import '../../application/taste_deck.dart';
import '../../application/taste_deck_controller.dart';
import '../../application/taste_result.dart';
import '../../domain/taste_models.dart';
import '../taste_routes.dart';
import '../widgets/hub_cards.dart';
import '../widgets/hub_state.dart';
import '../widgets/hub_visitor.dart';
import '../widgets/introduction_watch.dart';
import '../widgets/taste_actions.dart';
import '../widgets/taste_gate.dart';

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
        actions: [
          if (access is TasteMember)
            RelayIconButton(
              icon: Icons.settings_rounded,
              tooltip: l10n.tasteSettings,
              onPressed: () => pushOnce(context, TasteRoutes.settingsName),
            ),
        ],
        // Always in reach, however long the explanation gets.
        bottomBar: access is TasteNewcomer
            ? RelayButton(
                label: l10n.tasteJoinStart,
                size: RelayButtonSize.large,
                expand: true,
                onPressed: () => pushOnce(context, TasteRoutes.joinName),
              )
            : null,
        child: RefreshIndicator(
          onRefresh: () => _refresh(context, ref),
          child: LayoutBuilder(
            builder: (context, constraints) => ListView(
              key: const PageStorageKey('memes-hub'),
              physics: const AlwaysScrollableScrollPhysics(),
              padding: EdgeInsets.fromLTRB(
                RelaySpacing.xl,
                RelaySpacing.sm,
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
                      final TasteUnavailable access => HubUnavailable(
                        access,
                        changing: changing,
                      ),
                      TasteRefused() => HubNotice(
                        l10n.tasteRefused,
                        art: RelayIllustrationKind.emptyChats,
                      ),
                      TasteNewcomer() => const HubNewcomer(),
                      TasteMember() => IntroductionWatch(
                        child: _Places(
                          access,
                          room:
                              constraints.maxHeight -
                              relayBottomScrollPadding(context),
                        ),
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

class _Places extends ConsumerWidget {
  const _Places(this.member, {required this.room});

  final TasteMember member;

  /// Height of the page.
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
    final stopped = HubState.isStopped(member.membership);
    final open = introduction is IntroductionOpen;
    // The block above leads to an open introduction, except for somebody who
    // is paused or has introductions off: they can still answer and report it.
    final hidden = introduction is IntroductionFailed || (stopped && open);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        HubState(member: member, deck: deck, answered: answered),
        const SizedBox(height: RelaySpacing.lg),
        HubCards(member: member, deck: deck, answered: answered, room: room),
        // Somebody new stands alone: only the answer matters then.
        if (stopped || !open || introduction.introduction.reply != null) ...[
          const SizedBox(height: RelaySpacing.lg),
          RelaySection(
            children: [
              if (hidden)
                RelaySettingsRow(
                  icon: Icons.waving_hand_rounded,
                  title: l10n.tasteIntroduction,
                  chevron: true,
                  onTap: () => openIntroduction(context, ref),
                ),
              RelaySettingsRow(
                icon: Icons.bar_chart_rounded,
                title: l10n.tasteYours,
                subtitle: l10n.tasteYoursHelp,
                chevron: true,
                onTap: () => pushOnce(context, TasteRoutes.yoursName),
              ),
            ],
          ),
        ],
      ],
    );
  }
}
