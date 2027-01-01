import '../../../bridge/generated/api.dart' as bridge_api;
import '../../../bridge/generated/api/guest.dart' as guest;
import '../../../bridge/generated/api/together.dart' as bridge;
import '../../../core/errors/bridge_error_mapper.dart';
import '../../../core/errors/relay_failure.dart';
import '../../../services/engine/account_engine.dart';
import '../../../services/local_storage/data_directory.dart';
import '../../../services/secure_storage/database_key_store.dart';
import '../../../services/secure_storage/guest_database_key_store.dart';
import '../../../services/secure_storage/secure_key_value_store.dart';
import '../domain/campfire_game.dart';
import '../domain/campfire_puzzle.dart';
import 'bridge_campfire_repository.dart';
import 'campfire_repository.dart';
import 'guest_campfire_repository.dart';

BridgeErrorFields? _error(Object error) => error is bridge_api.BridgeError
    ? (code: error.code, message: error.message)
    : null;

/// Bridge seam for the independent guest store.
abstract class GuestCampfireBridgeApi {
  Future<void> open(String directory, List<int> key);
  Future<bool> takeRecoveryNotice();
  Future<bridge.CampfireBoard> game(String id);
  Future<bridge.CampfireBoard> save(String id, String cells, int activeMs);
  Future<bridge.CampfireBoard> hint(String id, int activeMs);
  Future<List<String>> solvedDays(String from, String to);
  Future<guest.GuestProgress> progress();
  Future<void> copy(String serverUrl, String userId, String sessionId);
  Future<void> clear(String directory);
}

class FrbGuestCampfireBridgeApi implements GuestCampfireBridgeApi {
  const FrbGuestCampfireBridgeApi();

  @override
  Future<void> open(String directory, List<int> key) =>
      guest.guestOpen(directory: directory, key: key);

  @override
  Future<bool> takeRecoveryNotice() => guest.guestTakeRecoveryNotice();

  @override
  Future<bridge.CampfireBoard> game(String id) => guest.guestGame(puzzleId: id);

  @override
  Future<bridge.CampfireBoard> save(String id, String cells, int activeMs) =>
      guest.guestSave(puzzleId: id, cells: cells, activeMs: activeMs);

  @override
  Future<bridge.CampfireBoard> hint(String id, int activeMs) =>
      guest.guestHint(puzzleId: id, activeMs: activeMs);

  @override
  Future<List<String>> solvedDays(String from, String to) =>
      guest.guestSolvedDays(fromId: from, toId: to);

  @override
  Future<guest.GuestProgress> progress() => guest.guestProgress();

  @override
  Future<void> copy(String serverUrl, String userId, String sessionId) =>
      guest.guestCopyToAccount(
        serverUrl: serverUrl,
        userId: userId,
        sessionId: sessionId,
      );

  @override
  Future<void> clear(String directory) =>
      guest.guestClear(directory: directory);
}

/// Opens lazily, shares concurrent openings, and allows a failed opening to retry.
///
/// Play never touches the account. Only comparing and copying use [_account],
/// the signed-in account's engine at the time of the call: right after a
/// sign-in nobody may have told the engine where its database is, and the
/// [AccountEngine] does that (CE-020).
class BridgeGuestCampfireRepository
    implements GuestCampfireRepository, CampfireRepository {
  BridgeGuestCampfireRepository(
    this._storage, {
    required this._account,
    this._dataDirectory = applicationSupportDirectory,
    this._api = const FrbGuestCampfireBridgeApi(),
  });

  final SecureKeyValueStore _storage;
  final AccountEngine Function() _account;
  final DataDirectory _dataDirectory;
  final GuestCampfireBridgeApi _api;
  String? _directory;
  GuestDatabaseKeyStore? _keys;
  Future<void>? _opening;
  Future<void>? _clearing;
  int _clears = 0;

  Future<void> _prepare() async {
    final directory = _directory ??= await _dataDirectory();
    _keys ??= GuestDatabaseKeyStore(_storage, directory);
  }

  Future<void> _afterClear() async {
    while (_clearing != null) {
      try {
        await _clearing;
      } on Object {
        // Its caller is told. Opening repairs what a stopped clear left.
      }
    }
  }

  Future<void> _open() async {
    await _afterClear();
    final existing = _opening;
    if (existing != null) return existing;
    final opening = () async {
      await _prepare();
      try {
        final key = await _keys!.readOrCreate();
        await _api.open(_directory!, key);
      } on DatabaseKeyCorrupted {
        throw const RelayFailure(RelayErrorCode.storage);
      }
    }();
    _opening = opening;
    try {
      await opening;
    } on Object {
      if (identical(_opening, opening)) _opening = null;
      rethrow;
    }
  }

  Future<T> _call<T>(Future<T> Function() action, {bool writes = false}) =>
      guardBridgeCall(() async {
        final clears = _clears;
        await _open();
        // A board from before a clear must not come back in the new store.
        if (writes && clears != _clears) {
          throw const RelayFailure(RelayErrorCode.stale);
        }
        return action();
      }, unwrapBridgeError: _error);

  @override
  CampfireRepository get games => this;

  @override
  Future<bool> takeRecoveryNotice() => _call(_api.takeRecoveryNotice);

  @override
  Future<GuestProgress> progress() => guardBridgeCall(() async {
    await _afterClear();
    if (_opening == null) {
      await _prepare();
      // Asking makes no key and no database where there is none.
      if (_opening == null && !await _keys!.isUsed()) {
        return const GuestProgress(solved: 0, started: 0, newForAccount: false);
      }
    }
    final value = await _call(_compare);
    return GuestProgress(
      solved: value.solved,
      started: value.started,
      newForAccount: value.newForAccount,
    );
  }, unwrapBridgeError: _error);

  Future<guest.GuestProgress> _compare() async {
    try {
      return await _api.progress();
    } on bridge_api.BridgeError catch (error) {
      if (RelayErrorCode.fromWire(error.code) !=
          RelayErrorCode.chatNotConfigured) {
        rethrow;
      }
      return _account().runForAccount(_api.progress);
    }
  }

  @override
  Future<void> saveToAccount({
    required String serverUrl,
    required String userId,
    required String sessionId,
  }) => _call(
    () =>
        _account().runForAccount(() => _api.copy(serverUrl, userId, sessionId)),
    writes: true,
  );

  @override
  Future<void> clear() => guardBridgeCall(() async {
    final previous = _clearing;
    if (previous != null) return previous;
    final clearing = () async {
      final opening = _opening;
      if (opening != null) {
        try {
          await opening;
        } on Object {
          // Clear also repairs a store that can't be opened.
        }
      }
      await _prepare();
      _opening = null;
      // The database first: without its key it could never be read again.
      await _api.clear(_directory!);
      await _keys!.delete();
    }();
    _clearing = clearing;
    try {
      await clearing;
    } finally {
      _clears += 1;
      _clearing = null;
    }
  }, unwrapBridgeError: _error);

  @override
  Future<CampfireGame> open(String puzzleId) => _call(
    () async =>
        BridgeCampfireRepository.mapCampfireGame(await _api.game(puzzleId)),
  );

  @override
  Future<CampfireGame> save(
    String puzzleId,
    List<FireCell> cells,
    Duration active,
  ) => _call(
    () async => BridgeCampfireRepository.mapCampfireGame(
      await _api.save(
        puzzleId,
        cells.map(BridgeCampfireRepository.campfireCellLetter).join(),
        active.inMilliseconds,
      ),
    ),
    writes: true,
  );

  @override
  Future<CampfireGame> hint(String puzzleId, Duration active) => _call(
    () async => BridgeCampfireRepository.mapCampfireGame(
      await _api.hint(puzzleId, active.inMilliseconds),
    ),
    writes: true,
  );

  @override
  Future<List<DateTime>> solvedDays(DateTime from, DateTime to) => _call(
    () async => [
      for (final id in await _api.solvedDays(dailyId(from), dailyId(to)))
        if (CampfirePuzzle.parse(id) case DailyCampfire(:final day)) day,
    ],
  );

  @override
  Future<String> shareText(String puzzleId) async =>
      throw const RelayFailure(RelayErrorCode.notSignedIn);

  @override
  String dailyId(DateTime day) => BridgeCampfireRepository.campfireDailyId(day);
}
