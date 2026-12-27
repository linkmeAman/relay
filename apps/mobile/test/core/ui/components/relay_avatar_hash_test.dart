import 'package:relay/core/ui/theme/relay_look.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/components/relay_avatar.dart';
import 'package:relay/core/ui/theme/app_theme.dart';
import 'package:relay/core/ui/tokens/relay_colors.dart';

/// Avatar colors come from a stable FNV-1a 32-bit hash of the lowercase
/// handle, mod 6 (`design/10` §2.2). The vectors were computed independently
/// (offset basis 0x811c9dc5, prime 0x01000193, over UTF-8 bytes).
void main() {
  group('FNV-1a 32-bit vectors', () {
    const vectors = <String, int>{
      '': 0x811c9dc5,
      'a': 0xe40c292c,
      'foobar': 0xbf9cf968,
      'alice': 0x872213e7,
      'bob': 0x86c6a0d4,
      'asha': 0x2db1073a,
      'relay_user_42': 0x734f5f77,
      'zoë': 0x4314427c,
    };
    vectors.forEach((input, expected) {
      test('"$input" hashes to 0x${expected.toRadixString(16)}', () {
        expect(RelayAvatar.fnv1a32(input), expected);
      });
    });
  });

  group('palette index', () {
    const indices = <String, int>{
      'alice': 5,
      'bob': 2,
      'asha': 2,
      'relay_user_42': 3,
    };
    indices.forEach((handle, index) {
      test('@$handle always maps to palette entry $index', () {
        expect(RelayAvatar.paletteIndexOf(handle), index);
      });
    });

    test('case and a leading @ do not change the color', () {
      expect(RelayAvatar.paletteIndexOf('@Alice'), 5);
      expect(RelayAvatar.paletteIndexOf('ALICE'), 5);
    });

    test('the index is the hash mod 6, not a code-unit sum', () {
      for (final handle in ['alice', 'bob', 'asha', 'relay_user_42']) {
        expect(
          RelayAvatar.paletteIndexOf(handle),
          RelayAvatar.fnv1a32(handle) % 6,
        );
      }
    });
  });

  testWidgets('the avatar paints its palette entry', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        theme: AppTheme.forLook(RelayLook.fresh),
        home: const Center(child: RelayAvatar(handle: 'alice')),
      ),
    );
    final box = tester.widget<Container>(
      find.descendant(
        of: find.byType(RelayAvatar),
        matching: find.byType(Container),
      ),
    );
    final decoration = box.decoration! as BoxDecoration;
    final (background, foreground) = RelayColors.freshSemantic.avatarPalette[5];
    expect(decoration.color, background);
    expect(tester.widget<Text>(find.text('AL')).style?.color, foreground);
  });
}
