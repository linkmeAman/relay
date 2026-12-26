import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/brand/relay_meme_icon.dart';

import '../components/harness.dart';

Future<Uint8List> _render(CustomPainter painter, double size) async {
  final recorder = ui.PictureRecorder();
  painter.paint(Canvas(recorder), Size.square(size));
  final image = recorder.endRecording().toImageSync(size.toInt(), size.toInt());
  final bytes = await image.toByteData();
  image.dispose();
  return bytes!.buffer.asUint8List();
}

int _inkedPixels(Uint8List rgba) {
  var count = 0;
  for (var i = 3; i < rgba.length; i += 4) {
    if (rgba[i] != 0) count += 1;
  }
  return count;
}

void main() {
  group('RelayMemeIcon', () {
    testWidgets('follows IconTheme size and color', (tester) async {
      const ink = Color(0xFF8A3B12);
      await tester.pumpWidget(
        harness(
          const IconTheme(
            data: IconThemeData(size: 32, color: ink),
            child: RelayMemeIcon(),
          ),
        ),
      );
      expect(tester.getSize(find.byType(RelayMemeIcon)), const Size.square(32));
      expect(find.byType(RelayMemeIcon), isNot(paintsNothing));
    });

    testWidgets('outlined and filled draw distinct icons', (tester) async {
      await tester.pumpWidget(
        harness(
          const Row(
            children: [
              RelayMemeIcon(key: Key('outlined')),
              RelayMemeIcon(key: Key('filled'), filled: true),
            ],
          ),
        ),
      );
      final outlinedPaint = tester.widget<CustomPaint>(
        find.descendant(
          of: find.byKey(const Key('outlined')),
          matching: find.byType(CustomPaint),
        ),
      );
      final filledPaint = tester.widget<CustomPaint>(
        find.descendant(
          of: find.byKey(const Key('filled')),
          matching: find.byType(CustomPaint),
        ),
      );
      // Reading pixels back is real work of the engine, which the fake clock of a
      // widget test never completes.
      final (outlinedRgba, filledRgba) = (await tester.runAsync(
        () async => (
          await _render(outlinedPaint.painter!, 24),
          await _render(filledPaint.painter!, 24),
        ),
      ))!;
      expect(_inkedPixels(filledRgba), greaterThan(_inkedPixels(outlinedRgba)));
      expect(
        filledPaint.painter!.shouldRepaint(outlinedPaint.painter!),
        isTrue,
      );
      expect(
        outlinedPaint.painter!.shouldRepaint(outlinedPaint.painter!),
        isFalse,
      );
    });
  });
}
