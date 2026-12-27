import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/components/relay_badge.dart';
import 'package:relay/core/ui/components/relay_card_slice.dart';
import 'package:relay/core/ui/components/relay_chat_row.dart';

import '../goldens/golden_harness.dart';
import 'harness.dart';

const _date = 'Dec 25, 2025';
const _longest = '@wilhelmina_montgomery_waterhouse';

/// A chat row on the narrowest phone with the app's own fonts, so that widths
/// are those of a phone (UID-011).
void main() {
  setUpAll(loadGoldenFonts);

  Future<void> pumpRow(
    WidgetTester tester, {
    required double scale,
    String title = '@jaya_dev',
    String? time = _date,
    RelayPreviewKind kind = RelayPreviewKind.draft,
    int unread = 0,
    TextDirection direction = TextDirection.ltr,
  }) async {
    usePhone(tester, size: const Size(320, 640));
    await tester.pumpWidget(
      harness(
        textScaler: TextScaler.linear(scale),
        Directionality(
          textDirection: direction,
          // The sides of a chat in the list.
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 16),
            child: RelayCardSlice(
              index: 0,
              length: 1,
              child: RelayChatRow(
                handle: 'jaya_dev',
                title: title,
                preview: 'I will bring the tickets, so you only have to come',
                previewKind: kind,
                time: time,
                unreadCount: unread,
                semanticsLabel: title,
              ),
            ),
          ),
        ),
      ),
    );
    expect(tester.takeException(), isNull);
  }

  RenderParagraph paragraph(WidgetTester tester, String text) =>
      tester.renderObject(find.text(text));

  /// Not cut, and on one line.
  void expectWhole(WidgetTester tester, String text) {
    final drawn = paragraph(tester, text);
    expect(drawn.didExceedMaxLines, isFalse, reason: text);
    expect(
      drawn.size.width,
      greaterThanOrEqualTo(drawn.getMaxIntrinsicWidth(double.infinity)),
      reason: text,
    );
  }

  // 1.2999999: what Android hands over for its 130% setting.
  for (final scale in [1.0, 1.2999999, 1.3, 2.0]) {
    testWidgets('name, "Draft:" and date are whole at $scale', (tester) async {
      await pumpRow(tester, scale: scale, unread: 2);
      expectWhole(tester, '@jaya_dev');
      expectWhole(tester, 'Draft:');
      // A long date may take two lines beside the badge.
      expect(paragraph(tester, _date).didExceedMaxLines, isFalse);
      final name = tester.getRect(find.text('@jaya_dev'));
      final word = tester.getRect(find.text('Draft:'));
      final time = tester.getRect(find.text(_date));
      final badge = tester.getRect(find.byType(RelayBadge));
      if (scale == 1) {
        expect(time.left, greaterThanOrEqualTo(name.right + 8));
        expect(badge.top, greaterThan(time.bottom));
      } else {
        expect(time.left, name.left);
        expect(time.top, greaterThan(word.bottom));
        expect(badge.top, greaterThan(word.bottom));
        expect(badge.left, greaterThanOrEqualTo(time.right + 8));
      }
      expect(badge.right, 320 - 16 - 16, reason: 'inside the padding');
    });
  }

  testWidgets('a date that takes half of the room moves below the preview', (
    tester,
  ) async {
    bool below(String time) =>
        tester.getRect(find.text(time)).top >
        tester.getRect(find.text('Draft:')).bottom;
    await pumpRow(tester, scale: 1.25);
    expect(below(_date), isTrue);
    await pumpRow(tester, scale: 1.25, time: '09:41');
    expect(below('09:41'), isFalse);
    // Android's 130% setting: a short time moves too.
    await pumpRow(tester, scale: 1.2999999, time: '09:41');
    expect(below('09:41'), isTrue);
  });

  testWidgets('the longest name is cut at 100% and wraps at 200%', (
    tester,
  ) async {
    await pumpRow(tester, scale: 1, title: _longest);
    expect(paragraph(tester, _longest).didExceedMaxLines, isTrue);

    await pumpRow(tester, scale: 2, title: _longest, unread: 120);
    final name = paragraph(tester, _longest);
    expect(name.didExceedMaxLines, isFalse);
    final last = name.getBoxesForSelection(
      const TextSelection(
        baseOffset: _longest.length - 1,
        extentOffset: _longest.length,
      ),
    );
    expect(last.single.bottom, lessThanOrEqualTo(name.size.height));
    expect(last.single.top, greaterThan(44), reason: 'not on the first line');
  });

  testWidgets("the app's own words wrap at 200%, a message is cut", (
    tester,
  ) async {
    const message = 'I will bring the tickets, so you only have to come';
    await pumpRow(tester, scale: 2, kind: RelayPreviewKind.parked);
    expect(paragraph(tester, 'Message deleted').didExceedMaxLines, isFalse);
    await pumpRow(tester, scale: 2, kind: RelayPreviewKind.none);
    expect(paragraph(tester, message).didExceedMaxLines, isFalse);
    await pumpRow(tester, scale: 2, kind: RelayPreviewKind.peer);
    expect(paragraph(tester, message).didExceedMaxLines, isTrue);
  });

  testWidgets('without time and badge there is no empty line', (tester) async {
    double height() => tester.getSize(find.byType(RelayChatRow)).height;
    await pumpRow(tester, scale: 2, time: null);
    final without = height();
    await pumpRow(tester, scale: 2);
    expect(height(), greaterThanOrEqualTo(without + 4 + 32));
  });

  for (final scale in [1.0, 2.0]) {
    testWidgets('right to left the row mirrors, not the name, at $scale', (
      tester,
    ) async {
      const name = '\u2066$_longest\u2069';
      await pumpRow(
        tester,
        scale: scale,
        title: name,
        unread: 1,
        direction: TextDirection.rtl,
      );
      final drawn = paragraph(tester, name);
      if (scale == 1) {
        // A cut belongs at the end of the name, not before its @.
        expect(drawn.didExceedMaxLines, isTrue);
        expect(drawn.textDirection, TextDirection.ltr);
      } else {
        // The last line starts at the avatar, like the lines above it.
        final end = drawn.getBoxesForSelection(
          const TextSelection(
            baseOffset: _longest.length,
            extentOffset: _longest.length + 1,
          ),
        );
        expect(
          end.single.right,
          moreOrLessEquals(drawn.size.width, epsilon: 1),
        );
      }
      double left(int offset) => drawn
          .getBoxesForSelection(
            TextSelection(baseOffset: offset, extentOffset: offset + 1),
          )
          .single
          .left;
      expect(left(1), lessThan(left(2)));
      expect(tester.getRect(find.byType(RelayBadge)).left, 16 + 16);
    });
  }
}
