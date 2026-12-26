import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../data/taste_repository.dart';

/// Checks that the bytes are a picture, so that nobody answers a card they
/// can't see. Replaceable, because decoding needs a real engine.
final tastePictureCheckProvider = Provider<Future<void> Function(Uint8List)>(
  (ref) => _decode,
);

Future<void> _decode(Uint8List bytes) async {
  final codec = await ui.instantiateImageCodec(bytes);
  try {
    (await codec.getNextFrame()).image.dispose();
  } finally {
    codec.dispose();
  }
}

/// The bytes of a picture while a widget shows or expects it. The engine keeps
/// them on the phone; here is no second store (UIA-028).
final tastePictureProvider = FutureProvider.autoDispose
    .family<Uint8List, String>((ref, hash) async {
      final check = ref.watch(tastePictureCheckProvider);
      final bytes = await ref.watch(tasteRepositoryProvider).picture(hash);
      await check(bytes);
      return bytes;
    }, retry: (_, _) => null);
