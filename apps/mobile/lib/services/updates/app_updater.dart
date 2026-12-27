import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

/// The announcement address configured for update checks.
const relayUpdateUrl = String.fromEnvironment('RELAY_UPDATE_URL');

const _buildKey = 'build';
const _versionKey = 'version';
const _nameKey = 'name';
const _sizeKey = 'size';
const _sha256Key = 'sha256';
const _bytesKey = 'bytes';
const _totalKey = 'total';
const _reasonKey = 'reason';
const _sdkKey = 'sdk';
const _abisKey = 'abis';

/// A release offered for this device.
class UpdateOffer {
  const UpdateOffer({
    required this.build,
    required this.version,
    required this.name,
    required this.size,
    required this.sha256,
  });

  /// The release build number.
  final int build;

  /// The release version.
  final String version;

  /// The APK file name.
  final String name;

  /// The APK size in bytes.
  final int size;

  /// The expected SHA-256 digest.
  final String sha256;

  /// The offer fields sent to Android.
  Map<String, Object> toMap() => {
    _buildKey: build,
    _versionKey: version,
    _nameKey: name,
    _sizeKey: size,
    _sha256Key: sha256,
  };
}

/// The current download, if any.
sealed class UpdateDownload {
  const UpdateDownload();
}

/// No download is available.
class UpdateNothing extends UpdateDownload {
  const UpdateNothing();
}

/// A download is in progress; counts are in bytes.
class UpdateRunning extends UpdateDownload {
  const UpdateRunning(this.bytes, this.total);

  /// Bytes downloaded so far.
  final int bytes;

  /// Total bytes, or -1 when Android does not know.
  final int total;
}

/// A download is waiting for Wi-Fi, a connection, or a retry.
class UpdateWaiting extends UpdateDownload {
  const UpdateWaiting(this.reason);

  /// The stable reason code.
  final String reason;
}

/// The downloaded file is present at the expected size.
class UpdateFinished extends UpdateDownload {
  const UpdateFinished();
}

/// The download failed with a stable reason code.
class UpdateFailed extends UpdateDownload {
  const UpdateFailed(this.reason);

  /// The stable reason code.
  final String reason;
}

/// The current offer, postponement and download.
class UpdateState {
  const UpdateState({
    this.offer,
    this.later = false,
    this.download = const UpdateNothing(),
  });

  /// The current offer, if one exists.
  final UpdateOffer? offer;

  /// Whether this offer is postponed.
  final bool later;

  /// The state of its download.
  final UpdateDownload download;
}

/// Device details used to select an update.
class UpdateDeviceInfo {
  const UpdateDeviceInfo(this.build, this.sdk, this.abis);

  /// The installed build number.
  final int build;

  /// The Android SDK level.
  final int sdk;

  /// Supported processor types, best first.
  final List<String> abis;
}

/// Stores update offers and manages their downloads.
abstract interface class AppUpdater {
  /// Reads the offer and download; errors return an empty state.
  Future<UpdateState> readState();

  /// Records and confirms an offer.
  Future<void> offerSeen(UpdateOffer offer);

  /// Removes a withdrawn offer and its download.
  Future<void> offerWithdrawn();

  /// Starts or retains a download; false means it could not be started.
  Future<bool> download(UpdateOffer offer, bool mobileDataAgreed, String title);

  /// Cancels the current download.
  Future<void> cancel();

  /// Postpones this build for three days.
  Future<void> later(int build);

  /// Reads device details, or null when unavailable.
  Future<UpdateDeviceInfo?> deviceInfo();
}

/// The default updater for platforms without updates.
class UnavailableAppUpdater implements AppUpdater {
  const UnavailableAppUpdater();
  @override
  Future<UpdateState> readState() async => const UpdateState();
  @override
  Future<void> offerSeen(UpdateOffer offer) async {}
  @override
  Future<void> offerWithdrawn() async {}
  @override
  Future<bool> download(
    UpdateOffer offer,
    bool mobileDataAgreed,
    String title,
  ) async => false;
  @override
  Future<void> cancel() async {}
  @override
  Future<void> later(int build) async {}
  @override
  Future<UpdateDeviceInfo?> deviceInfo() async => null;
}

/// The Android method channel adapter; errors return safe defaults.
class MethodChannelAppUpdater implements AppUpdater {
  MethodChannelAppUpdater({
    this.channel = const MethodChannel('relay/updates'),
    TargetPlatform? platform,
  }) : _platform = platform ?? defaultTargetPlatform;
  final MethodChannel channel;
  final TargetPlatform _platform;

  Future<Object?> _call(String method, [Object? arguments]) async {
    if (_platform != TargetPlatform.android) return null;
    try {
      return await channel.invokeMethod<Object?>(method, arguments);
    } on PlatformException {
      return null;
    } on MissingPluginException {
      return null;
    }
  }

  @override
  Future<UpdateState> readState() async {
    final value = await _call('readState');
    if (value is! Map) return const UpdateState();
    final UpdateDownload download = switch (value['status']) {
      'nothing' => const UpdateNothing(),
      'running' when value[_bytesKey] is int && value[_totalKey] is int =>
        UpdateRunning(value[_bytesKey] as int, value[_totalKey] as int),
      'waiting'
          when ['wifi', 'connection', 'retry'].contains(value[_reasonKey]) =>
        UpdateWaiting(value[_reasonKey] as String),
      'finished' => const UpdateFinished(),
      'failed'
          when [
            'no_room',
            'not_found',
            'refused',
            'unknown',
          ].contains(value[_reasonKey]) =>
        UpdateFailed(value[_reasonKey] as String),
      _ => const UpdateNothing(),
    };
    UpdateOffer? offer;
    if (value[_buildKey] is int &&
        value[_versionKey] is String &&
        value[_nameKey] is String &&
        value[_sizeKey] is int &&
        value[_sha256Key] is String) {
      offer = UpdateOffer(
        build: value[_buildKey] as int,
        version: value[_versionKey] as String,
        name: value[_nameKey] as String,
        size: value[_sizeKey] as int,
        sha256: value[_sha256Key] as String,
      );
    }
    return UpdateState(
      offer: offer,
      later: value['later'] == true,
      download: offer == null ? const UpdateNothing() : download,
    );
  }

  @override
  Future<void> offerSeen(UpdateOffer offer) async {
    await _call('offerSeen', offer.toMap());
  }

  @override
  Future<void> offerWithdrawn() async {
    await _call('offerWithdrawn');
  }

  @override
  Future<bool> download(
    UpdateOffer offer,
    bool mobileDataAgreed,
    String title,
  ) async {
    return await _call('download', {
          ...offer.toMap(),
          'mobileDataAgreed': mobileDataAgreed,
          'title': title,
        }) ==
        true;
  }

  @override
  Future<void> cancel() async {
    await _call('cancel');
  }

  @override
  Future<void> later(int build) async {
    await _call('later', {_buildKey: build});
  }

  @override
  Future<UpdateDeviceInfo?> deviceInfo() async {
    final value = await _call('deviceInfo');
    if (value is! Map ||
        value[_buildKey] is! int ||
        value[_sdkKey] is! int ||
        value[_abisKey] is! List ||
        !(value[_abisKey] as List).every((e) => e is String)) {
      return null;
    }
    return UpdateDeviceInfo(
      value[_buildKey] as int,
      value[_sdkKey] as int,
      List<String>.from(value[_abisKey] as List),
    );
  }
}

/// The updater used by the app.
final appUpdaterProvider = Provider<AppUpdater>(
  (ref) => const UnavailableAppUpdater(),
);
