import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/brand/relay_illustration.dart';
import 'package:relay/core/ui/brand/relay_mark.dart';
import 'package:relay/core/ui/brand/relay_wordmark.dart';

import '../components/harness.dart';

const _ink = Color(0xFF8A3B12);

/// Paints [painter] at [size] and returns the RGBA bytes.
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

RelayMarkPainter _markPainter(WidgetTester tester) {
  final paint = tester.widget<CustomPaint>(
    find.descendant(
      of: find.byType(RelayMark).first,
      matching: find.byType(CustomPaint),
    ),
  );
  return paint.painter! as RelayMarkPainter;
}

/// Every non-empty semantics label on screen.
List<String> _labels() => find.semantics
    .byPredicate((node) => node.label.isNotEmpty)
    .evaluate()
    .map((node) => node.label)
    .toList();

void main() {
  group('RelayMark', () {
    testWidgets('is the size asked for, in primary by default', (tester) async {
      await tester.pumpWidget(
        harness(
          const Column(
            children: [
              RelayMark(key: Key('24'), size: 24),
              RelayMark(key: Key('48'), size: 48),
              RelayMark(key: Key('96'), size: 96),
            ],
          ),
        ),
      );
      for (final size in [24.0, 48.0, 96.0]) {
        expect(
          tester.getSize(find.byKey(Key('${size.toInt()}'))),
          Size.square(size),
        );
      }
      expect(
        _markPainter(tester).color,
        schemeOf(tester, find.byType(Column).first).primary,
      );
    });

    testWidgets('takes a color and is drawn complete when static', (
      tester,
    ) async {
      await tester.pumpWidget(harness(const RelayMark(size: 48, color: _ink)));
      final painter = _markPainter(tester);
      expect(painter.color, _ink);
      expect(painter.progress, 1);
      expect(tester.hasRunningAnimations, isFalse);
      expect(find.byType(RelayMark), isNot(paintsNothing));
    });

    testWidgets('is decorative: hidden from screen readers', (tester) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(
        harness(const Column(children: [RelayMark(size: 48), Text('Relay')])),
      );
      expect(_labels(), ['Relay']);
      semantics.dispose();
    });

    testWidgets('animate draws in once over hero', (tester) async {
      await tester.pumpWidget(
        harness(const RelayMark(size: 96, animate: true)),
      );
      expect(_markPainter(tester).progress, lessThan(0.1));
      await tester.pump(const Duration(milliseconds: 450));
      expect(_markPainter(tester).progress, inExclusiveRange(0, 1));
      await tester.pump(const Duration(milliseconds: 460));
      expect(_markPainter(tester).progress, 1);
      expect(tester.hasRunningAnimations, isFalse);

      // A rebuild does not replay it.
      await tester.pumpWidget(
        harness(const RelayMark(size: 96, animate: true, color: _ink)),
      );
      expect(_markPainter(tester).progress, 1);
      expect(tester.hasRunningAnimations, isFalse);
    });

    testWidgets('animate is drawn complete under reduced motion (UID-012)', (
      tester,
    ) async {
      await tester.pumpWidget(
        harness(reduceMotion: true, const RelayMark(size: 96, animate: true)),
      );
      expect(_markPainter(tester).progress, 1);
      expect(tester.hasRunningAnimations, isFalse);
    });

    test('a partial draw paints less than the full mark', () async {
      final full = _inkedPixels(
        await _render(const RelayMarkPainter(color: _ink), 96),
      );
      final half = _inkedPixels(
        await _render(const RelayMarkPainter(color: _ink, progress: 0.4), 96),
      );
      expect(full, greaterThan(0));
      expect(half, inExclusiveRange(0, full));
    });

    test('repaints only when color, progress or tightness change', () {
      const base = RelayMarkPainter(color: _ink);
      expect(base.shouldRepaint(const RelayMarkPainter(color: _ink)), isFalse);
      expect(
        base.shouldRepaint(const RelayMarkPainter(color: _ink, progress: 0.5)),
        isTrue,
      );
      expect(
        base.shouldRepaint(const RelayMarkPainter(color: _ink, tight: true)),
        isTrue,
      );
    });
  });

  group('RelayWordmark', () {
    testWidgets('"relay" with the mark, read as the app name', (tester) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(
        harness(const Center(child: RelayWordmark(height: 32))),
      );
      expect(find.text('relay'), findsOneWidget);
      expect(find.byType(RelayMark), findsOneWidget);
      expect(tester.getSize(find.byType(RelayMark)), const Size.square(32));
      expect(tester.widget<Text>(find.text('relay')).style?.fontSize, 32);
      expect(find.bySemanticsLabel('Relay'), findsOneWidget);
      expect(find.bySemanticsLabel('relay'), findsNothing);
      semantics.dispose();
    });

    testWidgets('withMark false drops the glyph', (tester) async {
      await tester.pumpWidget(
        harness(
          const Center(child: RelayWordmark(height: 32, withMark: false)),
        ),
      );
      expect(find.byType(RelayMark), findsNothing);
      expect(find.text('relay'), findsOneWidget);
    });

    testWidgets('keeps its size at 200% text (UID-011)', (tester) async {
      await tester.pumpWidget(
        harness(const Center(child: RelayWordmark(height: 32))),
      );
      final normal = tester.getSize(find.byType(RelayWordmark));
      await tester.pumpWidget(
        harness(
          textScaler: doubleText,
          const Center(child: RelayWordmark(height: 32)),
        ),
      );
      expect(tester.takeException(), isNull);
      expect(tester.getSize(find.byType(RelayWordmark)), normal);
    });
  });

  group('RelayIllustration', () {
    testWidgets('all six kinds paint at 160 dp by default', (tester) async {
      for (final kind in RelayIllustrationKind.values) {
        await tester.pumpWidget(
          harness(Center(child: RelayIllustration(kind: kind))),
        );
        expect(tester.takeException(), isNull, reason: kind.name);
        expect(
          tester.getSize(find.byType(RelayIllustration)),
          const Size.square(160),
        );
        expect(
          find.byType(RelayIllustration),
          isNot(paintsNothing),
          reason: kind.name,
        );
      }
    });

    testWidgets('takes a size', (tester) async {
      await tester.pumpWidget(
        harness(
          const Center(
            child: RelayIllustration(
              kind: RelayIllustrationKind.offline,
              size: 96,
            ),
          ),
        ),
      );
      expect(
        tester.getSize(find.byType(RelayIllustration)),
        const Size.square(96),
      );
    });

    testWidgets('uses theme colors only', (tester) async {
      await tester.pumpWidget(
        harness(
          const Center(
            child: RelayIllustration(kind: RelayIllustrationKind.handoff),
          ),
        ),
      );
      final scheme = schemeOf(tester, find.byType(RelayIllustration));
      final painter =
          tester
                  .widget<CustomPaint>(
                    find.descendant(
                      of: find.byType(RelayIllustration),
                      matching: find.byType(CustomPaint),
                    ),
                  )
                  .painter!
              as RelayIllustrationPainter;
      expect(painter.primary, scheme.primary);
      expect(painter.primaryContainer, scheme.primaryContainer);
      expect(painter.neutral, scheme.onSurfaceVariant);
    });

    testWidgets('every kind is excluded from semantics', (tester) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(
        harness(
          Column(
            children: [
              for (final kind in RelayIllustrationKind.values)
                RelayIllustration(kind: kind, size: 48),
              const Text('Nothing here'),
            ],
          ),
        ),
      );
      expect(_labels(), ['Nothing here']);
      semantics.dispose();
    });

    test('the six kinds are six different drawings', () async {
      final drawings = <String>{};
      for (final kind in RelayIllustrationKind.values) {
        final rgba = await _render(
          RelayIllustrationPainter(
            kind: kind,
            primary: const Color(0xFFD9541E),
            primaryContainer: const Color(0xFFFFDBCB),
            neutral: const Color(0xFF52443C),
          ),
          160,
        );
        expect(_inkedPixels(rgba), greaterThan(0), reason: kind.name);
        drawings.add(String.fromCharCodes(rgba));
      }
      expect(drawings, hasLength(RelayIllustrationKind.values.length));
    });
  });
}
