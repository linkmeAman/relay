import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/errors/relay_failure.dart';
import '../data/contacts_repository.dart';

/// One person in the Settings -> Blocked people list (UIA-018, ADR-063).
class BlockedPersonItem {
  const BlockedPersonItem({
    required this.userId,
    required this.handle,
    this.nameHidden = false,
  });

  factory BlockedPersonItem.fromData(BlockedPerson person) {
    return BlockedPersonItem(
      userId: person.userId,
      handle: person.handle,
      nameHidden: person.nameHidden,
    );
  }

  final String userId;
  final String handle;
  final bool nameHidden;

  @override
  bool operator ==(Object other) =>
      other is BlockedPersonItem &&
      other.userId == userId &&
      other.handle == handle &&
      other.nameHidden == nameHidden;

  @override
  int get hashCode => Object.hash(userId, handle, nameHidden);
}

/// How an unblock from the list ended.
sealed class UnblockResult {
  const UnblockResult();
}

final class Unblocked extends UnblockResult {
  const Unblocked();
}

final class UnblockFailed extends UnblockResult {
  const UnblockFailed(this.failure);

  final RelayFailure failure;
}

/// Immutable view state of the Blocked people screen (UIA-019, UID-017).
sealed class BlockedPeopleState {
  const BlockedPeopleState();
}

final class BlockedPeopleLoading extends BlockedPeopleState {
  const BlockedPeopleLoading();
}

final class BlockedPeopleError extends BlockedPeopleState {
  const BlockedPeopleError(this.failure);

  final RelayFailure failure;
}

final class BlockedPeopleData extends BlockedPeopleState {
  BlockedPeopleData({
    required List<BlockedPersonItem> people,
    this.nextCursor,
    this.loadingMore = false,
    this.loadMoreFailure,
    Set<String> unblockingIds = const {},
  }) : people = List.unmodifiable(people),
       unblockingIds = Set.unmodifiable(unblockingIds);

  final List<BlockedPersonItem> people;
  final String? nextCursor;
  final bool loadingMore;
  final RelayFailure? loadMoreFailure;
  final Set<String> unblockingIds;

  BlockedPeopleData copyWith({
    List<BlockedPersonItem>? people,
    Object? nextCursor = _unset,
    bool? loadingMore,
    Object? loadMoreFailure = _unset,
    Set<String>? unblockingIds,
  }) {
    return BlockedPeopleData(
      people: people ?? this.people,
      nextCursor: nextCursor == _unset
          ? this.nextCursor
          : nextCursor as String?,
      loadingMore: loadingMore ?? this.loadingMore,
      loadMoreFailure: loadMoreFailure == _unset
          ? this.loadMoreFailure
          : loadMoreFailure as RelayFailure?,
      unblockingIds: unblockingIds ?? this.unblockingIds,
    );
  }

  static const Object _unset = Object();
}

final blockedPeopleControllerProvider =
    NotifierProvider.autoDispose<BlockedPeopleController, BlockedPeopleState>(
      BlockedPeopleController.new,
    );

/// Loads the caller's blocked people page by page from the server and handles
/// per-row unblocking (ADR-063, UIA-024).
class BlockedPeopleController extends Notifier<BlockedPeopleState> {
  int _generation = 0;

  @override
  BlockedPeopleState build() {
    ref.watch(contactsRepositoryProvider);
    final generation = ++_generation;
    ref.onDispose(() => _generation += 1);
    unawaited(_loadInitial(generation));
    return const BlockedPeopleLoading();
  }

  Future<void> _loadInitial(int generation) async {
    try {
      final page = await ref.read(contactsRepositoryProvider).blockedPeople();
      if (!ref.mounted || generation != _generation) return;
      state = BlockedPeopleData(
        people: page.people.map(BlockedPersonItem.fromData).toList(),
        nextCursor: page.nextCursor,
      );
      _fillEmptyList();
    } on RelayFailure catch (failure) {
      if (!ref.mounted || generation != _generation) return;
      state = BlockedPeopleError(failure);
    } on Object {
      if (!ref.mounted || generation != _generation) return;
      state = const BlockedPeopleError(RelayFailure(RelayErrorCode.internal));
    }
  }

  /// Reloads from the first page, e.g. after an initial load error.
  void reload() {
    final generation = ++_generation;
    state = const BlockedPeopleLoading();
    unawaited(_loadInitial(generation));
  }

  /// A page can be empty although more follow, for example when its people
  /// deleted their accounts. Nobody could scroll such a list, so it goes on by
  /// itself; "No blocked people" shows only after the last page.
  void _fillEmptyList() {
    final current = state;
    if (current is BlockedPeopleData &&
        current.people.isEmpty &&
        current.nextCursor != null) {
      unawaited(loadMore());
    }
  }

  /// Fetches the next page if there is one and none is on its way.
  Future<void> loadMore() async {
    final current = state;
    if (current is! BlockedPeopleData) return;
    final cursor = current.nextCursor;
    if (cursor == null || current.loadingMore) return;
    final generation = _generation;
    state = current.copyWith(loadingMore: true, loadMoreFailure: null);
    try {
      final page = await ref
          .read(contactsRepositoryProvider)
          .blockedPeople(cursor: cursor);
      if (!ref.mounted || generation != _generation) return;
      final latest = state;
      if (latest is! BlockedPeopleData) return;
      final seen = {for (final person in latest.people) person.userId};
      final appended = [
        ...latest.people,
        for (final person in page.people)
          if (seen.add(person.userId)) BlockedPersonItem.fromData(person),
      ];
      state = latest.copyWith(
        people: appended,
        // The same cursor again would never end.
        nextCursor: page.nextCursor == cursor ? null : page.nextCursor,
        loadingMore: false,
        loadMoreFailure: null,
      );
      _fillEmptyList();
    } on RelayFailure catch (failure) {
      if (!ref.mounted || generation != _generation) return;
      final latest = state;
      if (latest is! BlockedPeopleData) return;
      state = latest.copyWith(loadingMore: false, loadMoreFailure: failure);
    } on Object {
      if (!ref.mounted || generation != _generation) return;
      final latest = state;
      if (latest is! BlockedPeopleData) return;
      state = latest.copyWith(
        loadingMore: false,
        loadMoreFailure: const RelayFailure(RelayErrorCode.internal),
      );
    }
  }

  /// Unblocks [userId]; the row goes once the server confirmed it. Null when
  /// nothing was done: the list is gone or this request already runs.
  Future<UnblockResult?> unblock(String userId) async {
    final current = state;
    if (current is! BlockedPeopleData ||
        current.unblockingIds.contains(userId)) {
      return null;
    }
    final generation = _generation;
    state = current.copyWith(unblockingIds: {...current.unblockingIds, userId});
    try {
      await ref
          .read(contactsRepositoryProvider)
          .setBlocked(userId: userId, blocked: false);
      if (!ref.mounted || generation != _generation) return null;
      final latest = state;
      if (latest is BlockedPeopleData) {
        final remaining = [
          for (final person in latest.people)
            if (person.userId != userId) person,
        ];
        final ids = {...latest.unblockingIds}..remove(userId);
        state = latest.copyWith(people: remaining, unblockingIds: ids);
        _fillEmptyList();
      }
      return const Unblocked();
    } on RelayFailure catch (failure) {
      return _unblockFailed(userId, generation, failure);
    } on Object {
      const failure = RelayFailure(RelayErrorCode.internal);
      return _unblockFailed(userId, generation, failure);
    }
  }

  /// Null when the list has gone or was read anew since, as after a success.
  UnblockFailed? _unblockFailed(
    String userId,
    int generation,
    RelayFailure failure,
  ) {
    if (!ref.mounted || generation != _generation) return null;
    final latest = state;
    if (latest is BlockedPeopleData) {
      final ids = {...latest.unblockingIds}..remove(userId);
      state = latest.copyWith(unblockingIds: ids);
    }
    return UnblockFailed(failure);
  }
}
