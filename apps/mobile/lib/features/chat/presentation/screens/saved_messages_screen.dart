import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../app/router/routes.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_avatar.dart';
import '../../../../core/ui/components/relay_banner.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_card_slice.dart';
import '../../../../core/ui/components/relay_dialog.dart';
import '../../../../core/ui/components/relay_empty_view.dart';
import '../../../../core/ui/components/relay_error_view.dart';
import '../../../../core/ui/components/relay_icon_button.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/formatting/relay_timestamp_label.dart';
import '../../../../core/ui/navigation/push_once.dart';
import '../../../../core/ui/tokens/relay_layout.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/saved_messages_providers.dart';
import '../widgets/peer_name.dart';

class SavedMessagesScreen extends ConsumerStatefulWidget {
  const SavedMessagesScreen({super.key, this.conversationId, this.topBanner});

  final String? conversationId;
  final Widget? topBanner;

  @override
  ConsumerState<SavedMessagesScreen> createState() =>
      _SavedMessagesScreenState();
}

class _SavedMessagesScreenState extends ConsumerState<SavedMessagesScreen> {
  final _search = TextEditingController();
  String? _conversationId;
  String? _query;
  bool _working = false;
  int _done = 0;
  int _total = 0;
  int _generation = 0;
  Completer<void>? _loadCancellation;

  void _cancelLoad() {
    _loadCancellation?.complete();
    _loadCancellation = null;
  }

  @override
  void initState() {
    super.initState();
    _conversationId = widget.conversationId;
  }

  @override
  void didUpdateWidget(SavedMessagesScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.conversationId != widget.conversationId) {
      _generation++;
      _cancelLoad();
      _conversationId = widget.conversationId;
      _working = false;
      _query = null;
      _search.clear();
    }
  }

  @override
  void dispose() {
    _generation++;
    _cancelLoad();
    _search.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final filter = (conversationId: _conversationId, query: _query);
    final result = ref.watch(savedMessagesProvider(filter));
    final items = switch (result) {
      AsyncData(:final value) => value.items,
      _ => <SavedMessage>[],
    };
    final all = widget.conversationId == null
        ? ref
              .watch(savedMessagesProvider((conversationId: null, query: null)))
              .value
        : null;
    if (widget.conversationId == null) {
      ref.listen(savedMessagesProvider((conversationId: null, query: null)), (
        previous,
        next,
      ) {
        final selected = _conversationId;
        final items = next.value?.items;
        if (selected != null && items != null) {
          final conversations = items
              .map((item) => item.conversationId)
              .toSet();
          if (conversations.length < 2 || !conversations.contains(selected)) {
            setState(() => _conversationId = null);
          }
        }
      });
    }
    final people = <String, String>{};
    for (final item in all?.items ?? <SavedMessage>[]) {
      people[item.conversationId] = _personOf(context, item);
    }
    final busy = ref.watch(savedMessageActionsProvider);
    final online = ref.watch(savedMessagesOnlineProvider).value == true;
    ref.listen(savedMessageLoaderProvider, (previous, next) {
      if (previous != null && previous != next) {
        _generation++;
        _cancelLoad();
        setState(() {
          _working = false;
          _conversationId = widget.conversationId;
          _query = null;
          _search.clear();
        });
      }
    });
    return RelayScaffold(
      title: l10n.savedMessagesTitle,
      width: RelayContentWidth.list,
      topBanner: widget.topBanner,
      scroll: false,
      child: Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: RelayLayout.listWidth),
          child: ListView.builder(
            padding: const EdgeInsets.all(RelaySpacing.lg),
            itemCount: 2 + items.length,
            itemBuilder: (context, index) {
              if (index == 0) {
                return Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    RelayBanner(
                      message:
                          '${l10n.savedMessagesPrivacy}\n${l10n.savedMessagesSignOut}',
                      kind: RelayBannerKind.info,
                    ),
                    const SizedBox(height: RelaySpacing.lg),
                    // Else the field merges into the whole list item, and a
                    // screen reader taps the middle of that.
                    Semantics(
                      container: true,
                      child: RelayTextField(
                        label: l10n.savedMessagesSearch,
                        controller: _search,
                        onChanged: (value) => setState(
                          () => _query = value.isEmpty ? null : value,
                        ),
                      ),
                    ),
                    if (people.length >= 2) ...[
                      const SizedBox(height: RelaySpacing.lg),
                      LayoutBuilder(
                        builder: (context, constraints) => Wrap(
                          spacing: RelaySpacing.sm,
                          children: [
                            ChoiceChip(
                              label: Text(l10n.savedMessagesAll),
                              selected: _conversationId == null,
                              onSelected: (_) =>
                                  setState(() => _conversationId = null),
                            ),
                            for (final person in people.entries)
                              ConstrainedBox(
                                constraints: BoxConstraints(
                                  maxWidth: constraints.maxWidth,
                                ),
                                child: ChoiceChip(
                                  label: Text(
                                    person.value,
                                    overflow: TextOverflow.ellipsis,
                                  ),
                                  selected: _conversationId == person.key,
                                  onSelected: (_) => setState(
                                    () => _conversationId = person.key,
                                  ),
                                ),
                              ),
                          ],
                        ),
                      ),
                    ],
                    const SizedBox(height: RelaySpacing.lg),
                  ],
                );
              }
              if (index == 1) {
                return switch (result) {
                  AsyncLoading() => RelayLoadingView(
                    label: l10n.savedMessagesLoading,
                  ),
                  AsyncError() => RelayErrorView(
                    message: l10n.savedMessagesError,
                    onRetry: () =>
                        ref.invalidate(savedMessagesReadProvider(filter)),
                  ),
                  AsyncData(:final value) => Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      if (value.unavailable.isNotEmpty) ...[
                        Text(
                          l10n.savedMessagesUnavailable(
                            value.unavailable.length,
                          ),
                        ),
                        if (_working) ...[
                          const SizedBox(height: RelaySpacing.sm),
                          RelayLoadingView(
                            compact: true,
                            label: _total == 0
                                ? l10n.savedMessagesRemoving
                                : l10n.savedMessagesProgress(_done, _total),
                          ),
                        ],
                        Wrap(
                          spacing: RelaySpacing.sm,
                          children: [
                            RelayButton(
                              label: l10n.savedMessagesLoad,
                              variant: RelayButtonVariant.tonal,
                              onPressed: online && !_working
                                  ? () => _load(value.unavailable)
                                  : null,
                            ),
                            RelayButton(
                              label: l10n.savedMessagesRemoveAll,
                              variant: RelayButtonVariant.text,
                              onPressed: !_working
                                  ? () => _removeUnavailable(value.unavailable)
                                  : null,
                            ),
                          ],
                        ),
                        const SizedBox(height: RelaySpacing.lg),
                      ],
                      if (value.items.isEmpty &&
                          (value.unavailable.isEmpty || _query != null))
                        RelayEmptyView.icon(
                          icon: Icons.bookmark_rounded,
                          title:
                              _query == null &&
                                  _conversationId == widget.conversationId
                              ? l10n.savedMessagesEmpty
                              : l10n.savedMessagesNothingFound,
                        ),
                    ],
                  ),
                };
              }
              final item = items[index - 2];
              return Padding(
                padding: const EdgeInsets.only(bottom: RelaySpacing.sm),
                child: RelayCardSlice(
                  index: 0,
                  length: 1,
                  child: Padding(
                    padding: const EdgeInsets.all(RelaySpacing.sm),
                    child: Row(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Expanded(
                          child: InkWell(
                            onTap: () => pushOnce(
                              context,
                              AppRoutes.conversationName,
                              pathParameters: {
                                AppRoutes.conversationIdParam:
                                    item.conversationId,
                              },
                              queryParameters: {
                                AppRoutes.messageIdParam: item.messageId,
                              },
                            ),
                            child: Padding(
                              padding: const EdgeInsets.all(RelaySpacing.sm),
                              child: Column(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  Row(
                                    children: [
                                      ExcludeSemantics(
                                        child: RelayAvatar(
                                          handle: item.peerDeleted
                                              ? null
                                              : item.peerName,
                                        ),
                                      ),
                                      const SizedBox(width: RelaySpacing.sm),
                                      Expanded(
                                        child: Text(
                                          _personOf(context, item),
                                          style: Theme.of(context)
                                              .textTheme
                                              .titleMedium,
                                        ),
                                      ),
                                    ],
                                  ),
                                  const SizedBox(height: RelaySpacing.sm),
                                  Text(
                                    relayFullDateLabel(
                                      item.sentAt,
                                      locale: Localizations.localeOf(context),
                                    ),
                                    style: Theme.of(context)
                                        .textTheme
                                        .bodySmall,
                                  ),
                                  const SizedBox(height: RelaySpacing.sm),
                                  Text(
                                    item.text,
                                    maxLines: 3,
                                    overflow: TextOverflow.ellipsis,
                                  ),
                                ],
                              ),
                            ),
                          ),
                        ),
                        Semantics(
                          label: l10n.savedMessagesRemove,
                          button: true,
                          enabled: !busy.contains(item.messageId),
                          onTap: busy.contains(item.messageId)
                              ? null
                              : () => _remove(item),
                          child: ExcludeSemantics(
                            child: RelayIconButton(
                              icon: Icons.bookmark_rounded,
                              tooltip: l10n.savedMessagesRemove,
                              onPressed: busy.contains(item.messageId)
                                  ? null
                                  : () => _remove(item),
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              );
            },
          ),
        ),
      ),
    );
  }

  /// The person of the chat as every page draws them.
  String _personOf(BuildContext context, SavedMessage item) {
    final l10n = AppLocalizations.of(context);
    final handle = item.peerName;
    return handle == null
        ? l10n.savedMessagesUnavailableName
        : shownName(context, peerName(l10n, handle, deleted: item.peerDeleted));
  }

  Future<void> _remove(SavedMessage item) async {
    final l10n = AppLocalizations.of(context);
    final generation = _generation;
    try {
      final removed = await ref
          .read(savedMessageActionsProvider.notifier)
          .unsave(item.messageId);
      if (!mounted || generation != _generation || !removed) return;
      RelaySnackbar.show(
        context,
        message: l10n.savedMessagesRemoved,
        actionLabel: l10n.savedMessagesUndo,
        onAction: () {
          if (generation == _generation) unawaited(_undo(item));
        },
      );
    } on Object {
      if (mounted) {
        RelaySnackbar.show(context, message: l10n.savedMessagesActionError);
      }
    }
  }

  Future<void> _undo(SavedMessage item) async {
    final l10n = AppLocalizations.of(context);
    try {
      final result = await ref
          .read(savedMessageActionsProvider.notifier)
          .save(item.conversationId, item.messageId);
      if (!mounted || result == null || result == SaveMessageResult.saved) {
        return;
      }
      RelaySnackbar.show(
        context,
        message: result == SaveMessageResult.full
            ? l10n.savedMessagesFull
            : l10n.savedMessagesActionError,
      );
    } on Object {
      if (mounted) {
        RelaySnackbar.show(context, message: l10n.savedMessagesActionError);
      }
    }
  }

  Future<void> _load(List<UnavailableSavedMessage> entries) async {
    final l10n = AppLocalizations.of(context);
    final generation = _generation;
    final loader = ref.read(savedMessageLoaderProvider);
    final cancellation = _loadCancellation = Completer<void>();
    var gone = false;
    var failed = false;
    setState(() {
      _working = true;
      _done = 0;
      _total = entries.length;
    });
    for (final entry in entries) {
      try {
        if (await loader.load(
              entry.conversationId,
              entry.messageId,
              cancellation.future,
            ) ==
            LoadSavedMessageResult.gone) {
          gone = true;
        }
      } on Object {
        failed = true;
      }
      if (!mounted || generation != _generation) return;
      setState(() => _done++);
    }
    _loadCancellation = null;
    setState(() => _working = false);
    if (gone || failed) {
      RelaySnackbar.show(
        context,
        message: [
          if (gone) l10n.savedMessagesGone,
          if (failed) l10n.savedMessagesLoadError,
        ].join('\n'),
      );
    }
  }

  Future<void> _removeUnavailable(List<UnavailableSavedMessage> entries) async {
    final l10n = AppLocalizations.of(context);
    final generation = _generation;
    final confirmed = await RelayDialog.confirm(
      context,
      title: l10n.savedMessagesRemoveTitle,
      body: l10n.savedMessagesRemoveBody,
      confirmLabel: l10n.savedMessagesRemoveAll,
      cancelLabel: l10n.actionCancel,
      destructive: true,
    );
    if (!mounted || generation != _generation || !confirmed || _working) return;
    final actions = ref.read(savedMessageActionsProvider.notifier);
    var failed = false;
    setState(() {
      _working = true;
      _total = 0;
    });
    for (final entry in entries) {
      try {
        if (!await actions.unsave(entry.messageId)) failed = true;
      } on Object {
        failed = true;
      }
      if (!mounted || generation != _generation) return;
    }
    setState(() => _working = false);
    if (failed) {
      RelaySnackbar.show(context, message: l10n.savedMessagesActionError);
    }
  }
}
