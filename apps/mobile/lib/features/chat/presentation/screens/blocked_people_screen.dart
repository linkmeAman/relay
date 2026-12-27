import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_empty_view.dart';
import '../../../../core/ui/components/relay_error_view.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_settings_row.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/feedback/relay_haptics.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_radius.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/blocked_people_controller.dart';
import '../widgets/block_actions.dart';

/// Distance from the end of the list that loads the next page automatically.
const double _loadMoreExtent = 300;

/// Settings -> Blocked people (`design/15`, ADR-063, UIA-039, UID-017): lists
/// blocked accounts from the server page by page with per-row Unblock.
class BlockedPeopleScreen extends ConsumerStatefulWidget {
  const BlockedPeopleScreen({super.key, this.topBanner});

  final Widget? topBanner;

  @override
  ConsumerState<BlockedPeopleScreen> createState() =>
      _BlockedPeopleScreenState();
}

class _BlockedPeopleScreenState extends ConsumerState<BlockedPeopleScreen> {
  final _scroll = ScrollController();

  @override
  void initState() {
    super.initState();
    _scroll.addListener(_onScroll);
  }

  @override
  void dispose() {
    _scroll.removeListener(_onScroll);
    _scroll.dispose();
    super.dispose();
  }

  void _onScroll() {
    if (!_scroll.hasClients) return;
    if (_scroll.position.extentAfter >= _loadMoreExtent) return;
    final state = ref.read(blockedPeopleControllerProvider);
    if (state is BlockedPeopleData &&
        state.nextCursor != null &&
        !state.loadingMore &&
        state.loadMoreFailure == null) {
      ref.read(blockedPeopleControllerProvider.notifier).loadMore();
    }
  }

  Future<void> _unblock(BlockedPersonItem person) async {
    final l10n = AppLocalizations.of(context);
    final result = await ref
        .read(blockedPeopleControllerProvider.notifier)
        .unblock(person.userId);
    if (!mounted || result == null) return;
    if (result is UnblockFailed) RelayHaptics.error();
    RelaySnackbar.show(
      context,
      message: switch (result) {
        Unblocked() =>
          person.nameHidden
              ? l10n.blockedPeopleHiddenUnblocked
              : l10n.blockedPeopleUnblocked(person.handle),
        UnblockFailed(:final failure)
            when person.nameHidden &&
                failure.code != RelayErrorCode.rateLimited &&
                failure.code != RelayErrorCode.unauthorized &&
                failure.code != RelayErrorCode.tokenReused &&
                failure.code != RelayErrorCode.notSignedIn &&
                failure.code != RelayErrorCode.network &&
                failure.code != RelayErrorCode.storage =>
          l10n.blockedPeopleHiddenUnblockFailed,
        UnblockFailed(:final failure) => contactFailureText(
          l10n,
          failure,
          handle: person.handle,
          block: false,
        ),
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final state = ref.watch(blockedPeopleControllerProvider);
    return RelayScaffold(
      title: l10n.blockedPeopleTitle,
      width: RelayContentWidth.list,
      topBanner: widget.topBanner,
      scroll: false,
      child: switch (state) {
        BlockedPeopleLoading() => Center(
          child: RelayLoadingView(label: l10n.blockedPeopleLoading),
        ),
        BlockedPeopleError(:final failure) => Center(
          child: SingleChildScrollView(
            child: RelayErrorView(
              message: relayFailureText(l10n, failure),
              onRetry: relayFailureRetryable(failure)
                  ? () => ref
                        .read(blockedPeopleControllerProvider.notifier)
                        .reload()
                  : null,
            ),
          ),
        ),
        BlockedPeopleData(:final people, nextCursor: null)
            when people.isEmpty =>
          Center(
            child: SingleChildScrollView(
              child: RelayEmptyView.icon(
                icon: Icons.block_rounded,
                title: l10n.blockedPeopleEmptyTitle,
                message: l10n.blockedPeopleEmptyBody,
              ),
            ),
          ),
        BlockedPeopleData(
          :final people,
          :final nextCursor,
          :final loadingMore,
          :final loadMoreFailure,
          :final unblockingIds,
        ) =>
          _BlockedPeopleList(
            scroll: _scroll,
            people: people,
            nextCursor: nextCursor,
            loadingMore: loadingMore,
            loadMoreFailure: loadMoreFailure,
            unblockingIds: unblockingIds,
            onUnblock: _unblock,
            onLoadMore: () =>
                ref.read(blockedPeopleControllerProvider.notifier).loadMore(),
          ),
      },
    );
  }
}

class _BlockedPeopleList extends StatelessWidget {
  const _BlockedPeopleList({
    required this.scroll,
    required this.people,
    required this.nextCursor,
    required this.loadingMore,
    required this.loadMoreFailure,
    required this.unblockingIds,
    required this.onUnblock,
    required this.onLoadMore,
  });

  final ScrollController scroll;
  final List<BlockedPersonItem> people;
  final String? nextCursor;
  final bool loadingMore;
  final RelayFailure? loadMoreFailure;
  final Set<String> unblockingIds;
  final ValueChanged<BlockedPersonItem> onUnblock;
  final VoidCallback onLoadMore;

  bool get _hasFooter =>
      loadingMore || loadMoreFailure != null || nextCursor != null;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final scheme = Theme.of(context).colorScheme;
    final count = people.length + (_hasFooter ? 1 : 0);
    return ListView.builder(
      controller: scroll,
      padding: const EdgeInsets.symmetric(
        horizontal: RelaySpacing.lg,
        vertical: RelaySpacing.lg,
      ),
      itemCount: count,
      itemBuilder: (context, index) {
        final Widget child;
        if (index == people.length) {
          if (loadingMore) {
            child = Padding(
              padding: const EdgeInsets.all(RelaySpacing.lg),
              child: RelayLoadingView(
                label: l10n.blockedPeopleLoadingMore,
                compact: true,
              ),
            );
          } else if (loadMoreFailure case final failure?) {
            child = Padding(
              padding: const EdgeInsets.only(top: RelaySpacing.lg),
              child: RelayBanner(
                kind: RelayBannerKind.error,
                message: relayFailureText(l10n, failure),
                actionLabel: relayFailureRetryable(failure)
                    ? l10n.actionRetry
                    : null,
                onAction: onLoadMore,
              ),
            );
          } else {
            child = Padding(
              padding: const EdgeInsets.only(top: RelaySpacing.lg),
              child: Center(
                child: RelayButton(
                  label: l10n.blockedPeopleLoadMore,
                  variant: RelayButtonVariant.outlined,
                  onPressed: onLoadMore,
                ),
              ),
            );
          }
        } else {
          final person = people[index];
          final row = _BlockedPersonRow(
            key: ValueKey(person.userId),
            handle: person.handle,
            nameHidden: person.nameHidden,
            first: index == 0,
            last: index == people.length - 1,
            unblocking: unblockingIds.contains(person.userId),
            onUnblock: () => onUnblock(person),
          );
          child = index == 0
              ? row
              : Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    Divider(
                      height: 1,
                      thickness: 1,
                      indent: RelaySpacing.lg,
                      endIndent: RelaySpacing.lg,
                      color: scheme.outlineVariant,
                    ),
                    row,
                  ],
                );
        }
        return Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: RelayLayout.listWidth),
            child: child,
          ),
        );
      },
    );
  }
}

class _BlockedPersonRow extends StatelessWidget {
  const _BlockedPersonRow({
    super.key,
    required this.handle,
    required this.nameHidden,
    required this.first,
    required this.last,
    required this.unblocking,
    required this.onUnblock,
  });

  final String handle;
  final bool nameHidden;

  /// Where the card ends; it is built row by row, so each draws its corners.
  final bool first;
  final bool last;
  final bool unblocking;
  final VoidCallback onUnblock;

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final button = RelayButton(
      label: l10n.actionUnblock,
      variant: RelayButtonVariant.tonal,
      loading: unblocking,
      onPressed: unblocking ? null : onUnblock,
    );
    final stacked = MediaQuery.textScalerOf(context).scale(1) > 1.5;
    final row = RelaySettingsRow(
      title: nameHidden ? l10n.blockedPeopleHiddenName : '@$handle',
      icon: nameHidden ? Icons.person_outline_rounded : null,
      trailing: stacked ? null : button,
    );
    final content = !stacked
        ? row
        : Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            mainAxisSize: MainAxisSize.min,
            children: [
              row,
              Align(
                alignment: AlignmentDirectional.centerEnd,
                child: Padding(
                  padding: const EdgeInsetsDirectional.only(
                    end: RelaySpacing.lg,
                    bottom: RelaySpacing.sm,
                  ),
                  child: button,
                ),
              ),
            ],
          );
    const corner = Radius.circular(RelayRadius.md);
    // Read as one button, "@name, Unblock": a list of plain "Unblock" would
    // not say whom (UID-009).
    return MergeSemantics(
      child: Material(
        color: Theme.of(context).colorScheme.surfaceContainerLow,
        clipBehavior: Clip.antiAlias,
        borderRadius: BorderRadius.vertical(
          top: first ? corner : Radius.zero,
          bottom: last ? corner : Radius.zero,
        ),
        child: content,
      ),
    );
  }
}
