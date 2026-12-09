import 'package:flutter/semantics.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/components/relay_avatar.dart';
import 'package:relay/core/ui/components/relay_badge.dart';
import 'package:relay/core/ui/components/relay_chat_row.dart';
import 'package:relay/core/ui/components/relay_date_chip.dart';
import 'package:relay/core/ui/components/relay_date_separator.dart';
import 'package:relay/core/ui/components/relay_message_bubble.dart';
import 'package:relay/core/ui/components/relay_status_icon.dart';
import 'package:relay/core/ui/components/relay_unread_divider.dart';
import 'package:relay/core/ui/tokens/relay_semantic_colors.dart';
import 'package:relay/core/ui/tokens/relay_size.dart';

import 'harness.dart';

void main() {
  group('RelayAvatar', () {
    testWidgets('renders every size token', (tester) async {
      await tester.pumpWidget(
        harness(
          Column(
            children: [
              for (final size in RelayAvatarSize.all)
                RelayAvatar(key: ValueKey(size), handle: 'asha', size: size),
            ],
          ),
        ),
      );
      for (final size in RelayAvatarSize.all) {
        expect(tester.getSize(find.byKey(ValueKey(size))), Size.square(size));
      }
    });

    testWidgets('defaults to 48 dp and reads as @handle', (tester) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(harness(const RelayAvatar(handle: 'asha')));
      expect(tester.getSize(find.byType(RelayAvatar)), const Size.square(48));
      expect(find.bySemanticsLabel('@asha'), findsOneWidget);
      expect(find.bySemanticsLabel('AS'), findsNothing);
      semantics.dispose();
    });

    testWidgets('initials ignore the text scale', (tester) async {
      await tester.pumpWidget(
        harness(textScaler: doubleText, const RelayAvatar(handle: 'asha')),
      );
      expect(tester.takeException(), isNull);
      expect(tester.getSize(find.byType(RelayAvatar)), const Size.square(48));
    });
  });

  group('RelayChatRow', () {
    Widget row({
      String? preview = 'See you at noon',
      RelayPreviewKind kind = RelayPreviewKind.peer,
      RelayMessageStatus? status,
      int unread = 0,
      String? time = '09:41',
      VoidCallback? onTap = noop,
      VoidCallback? onLongPress,
      String title = '@asha',
    }) {
      return RelayChatRow(
        handle: 'asha',
        title: title,
        preview: preview,
        previewKind: kind,
        previewStatus: status,
        time: time,
        unreadCount: unread,
        semanticsLabel: '@asha, $unread unread, Yesterday, See you at noon',
        onTap: onTap,
        onLongPress: onLongPress,
      );
    }

    Text textOf(WidgetTester tester, String text) =>
        tester.widget<Text>(find.text(text));

    testWidgets('76 dp at least, a 56 dp avatar, lg padding', (tester) async {
      await tester.pumpWidget(harness(row()));
      expect(
        tester.getSize(find.byType(RelayChatRow)).height,
        greaterThanOrEqualTo(76),
      );
      final avatar = tester.getRect(find.byType(RelayAvatar));
      expect(avatar.size, const Size.square(56));
      expect(avatar.left, 16);
      expect(800 - tester.getRect(find.text('09:41')).right, 16);
    });

    testWidgets('title, then a one-line ellipsized preview', (tester) async {
      await tester.pumpWidget(harness(row()));
      final theme = Theme.of(tester.element(find.byType(RelayChatRow)));
      final title = textOf(tester, '@asha');
      expect(title.style?.fontSize, theme.textTheme.titleMedium?.fontSize);
      final preview = textOf(tester, 'See you at noon');
      expect(preview.maxLines, 1);
      expect(preview.overflow, TextOverflow.ellipsis);
      expect(preview.style?.fontSize, theme.textTheme.bodyMedium?.fontSize);
      expect(preview.style?.color, theme.colorScheme.onSurfaceVariant);
      expect(
        tester.getRect(find.text('See you at noon')).top,
        greaterThan(tester.getRect(find.text('@asha')).bottom),
      );
    });

    testWidgets('read rows have no badge and a neutral time', (tester) async {
      await tester.pumpWidget(harness(row()));
      final scheme = schemeOf(tester, find.byType(RelayChatRow));
      expect(find.byType(RelayBadge), findsNothing);
      expect(textOf(tester, '09:41').style?.color, scheme.onSurfaceVariant);
      expect(
        textOf(tester, 'See you at noon').style?.fontWeight,
        isNot(FontWeight.w600),
      );
    });

    testWidgets('unread is weight, color and a badge together (UID-013)', (
      tester,
    ) async {
      await tester.pumpWidget(harness(row(unread: 3)));
      final scheme = schemeOf(tester, find.byType(RelayChatRow));
      final title = textOf(tester, '@asha');
      expect(title.style?.color, scheme.onSurface);
      expect(title.style?.fontWeight, FontWeight.w600);
      final preview = textOf(tester, 'See you at noon');
      expect(preview.style?.color, scheme.onSurface);
      expect(preview.style?.fontWeight, FontWeight.w600);
      expect(textOf(tester, '09:41').style?.color, scheme.primary);
      expect(tester.widget<RelayBadge>(find.byType(RelayBadge)).count, 3);
      expect(
        tester.getRect(find.byType(RelayBadge)).top,
        greaterThan(tester.getRect(find.text('09:41')).bottom),
        reason: 'the badge sits under the time',
      );
    });

    testWidgets('self previews say "You: " with a tick for open states', (
      tester,
    ) async {
      for (final status in RelayMessageStatus.values) {
        await tester.pumpWidget(
          harness(row(kind: RelayPreviewKind.self, status: status)),
        );
        expect(find.text('You: See you at noon'), findsOneWidget);
        final shows =
            status == RelayMessageStatus.pending ||
            status == RelayMessageStatus.sent ||
            status == RelayMessageStatus.failed;
        expect(
          find.byType(RelayStatusIcon),
          shows ? findsOneWidget : findsNothing,
          reason: status.name,
        );
        if (shows) {
          final icon = tester.getRect(find.byType(RelayStatusIcon));
          expect(icon.size, const Size.square(16));
          expect(
            icon.right,
            lessThan(tester.getRect(find.text('You: See you at noon')).left),
          );
        }
      }
    });

    testWidgets('parked previews say "Message removed" in italics', (
      tester,
    ) async {
      await tester.pumpWidget(
        harness(row(kind: RelayPreviewKind.parked, preview: null)),
      );
      expect(
        textOf(tester, 'Message removed').style?.fontStyle,
        FontStyle.italic,
      );
    });

    testWidgets('failed previews show an error icon and "Not sent"', (
      tester,
    ) async {
      await tester.pumpWidget(harness(row(kind: RelayPreviewKind.failed)));
      final scheme = schemeOf(tester, find.byType(RelayChatRow));
      expect(textOf(tester, 'Not sent').style?.color, scheme.error);
      final icon = tester.widget<Icon>(find.byIcon(Icons.error_rounded));
      expect(icon.color, scheme.error);
      expect(icon.size, 16);
    });

    testWidgets('one merged button node with the screen label', (tester) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(harness(row(unread: 2, onLongPress: noop)));
      final node = tester.getSemantics(find.byType(RelayChatRow));
      expect(
        node,
        isSemantics(
          label: '@asha, 2 unread, Yesterday, See you at noon',
          isButton: true,
          hasTapAction: true,
          hasLongPressAction: true,
        ),
      );
      expect(node.mergeAllDescendantsIntoThisNode || !node.hasChildren, isTrue);
      expect(find.bySemanticsLabel('@asha'), findsNothing);
      expect(find.bySemanticsLabel('2'), findsNothing);
      semantics.dispose();
    });

    testWidgets('taps and long presses reach the callbacks', (tester) async {
      var taps = 0;
      var holds = 0;
      await tester.pumpWidget(
        harness(row(onTap: () => taps += 1, onLongPress: () => holds += 1)),
      );
      await tester.tap(find.byType(RelayChatRow));
      await tester.longPress(find.byType(RelayChatRow));
      expect(taps, 1);
      expect(holds, 1);
    });

    testWidgets('no button semantics without onTap', (tester) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(harness(row(onTap: null)));
      final data = tester
          .getSemantics(find.byType(RelayChatRow))
          .getSemanticsData();
      expect(data.flagsCollection.isButton, isFalse);
      expect(data.hasAction(SemanticsAction.tap), isFalse);
      semantics.dispose();
    });

    testWidgets('fits at 200% text scale on a small phone (UID-011)', (
      tester,
    ) async {
      usePhone(tester);
      await tester.pumpWidget(
        harness(
          textScaler: doubleText,
          Column(
            children: [
              row(
                title: '@a_very_long_handle_for_testing',
                unread: 120,
                time: 'Yesterday',
              ),
              row(
                kind: RelayPreviewKind.self,
                status: RelayMessageStatus.pending,
              ),
              row(kind: RelayPreviewKind.failed),
              row(kind: RelayPreviewKind.parked, preview: null),
            ],
          ),
        ),
      );
      expect(tester.takeException(), isNull);
      expect(
        tester.getSize(find.byType(RelayChatRow).first).height,
        greaterThan(76),
        reason: 'rows grow with the text',
      );
    });
  });

  group('RelayMessageBubble', () {
    RelayMessageBubble bubble({
      bool outgoing = true,
      RelayMessageStatus status = RelayMessageStatus.sent,
      String text = 'See you at noon',
      bool parked = false,
      RelayBubblePosition position = RelayBubblePosition.single,
      VoidCallback? onRetry,
      VoidCallback? onLongPress,
      String? senderLabel,
      Key? key,
    }) {
      return RelayMessageBubble(
        key: key,
        text: parked ? null : text,
        time: '14:02',
        outgoing: outgoing,
        status: status,
        statusLabel: status.name,
        retryLabel: 'Not sent · Tap for options',
        removedLabel: 'Message removed',
        senderLabel: senderLabel ?? (outgoing ? 'You' : '@asha'),
        parked: parked,
        position: position,
        onRetry: onRetry,
        onLongPress: onLongPress,
      );
    }

    BoxDecoration decorationOf(WidgetTester tester) =>
        tester
                .widget<Container>(
                  find
                      .descendant(
                        of: find.byType(RelayMessageBubble),
                        matching: find.byType(Container),
                      )
                      .first,
                )
                .decoration!
            as BoxDecoration;

    testWidgets('the baton corners follow the position and side', (
      tester,
    ) async {
      const round = Radius.circular(20);
      const joined = Radius.circular(8);
      const baton = Radius.circular(6);
      for (final outgoing in [true, false]) {
        for (final position in RelayBubblePosition.values) {
          await tester.pumpWidget(
            harness(bubble(outgoing: outgoing, position: position)),
          );
          final radius = decorationOf(tester).borderRadius! as BorderRadius;
          expect(
            radius,
            RelayMessageBubble.radiusFor(position, outgoing: outgoing),
          );
          final senderBottom = outgoing
              ? radius.bottomRight
              : radius.bottomLeft;
          final senderTop = outgoing ? radius.topRight : radius.topLeft;
          final otherTop = outgoing ? radius.topLeft : radius.topRight;
          final otherBottom = outgoing ? radius.bottomLeft : radius.bottomRight;
          final reason = '${outgoing ? 'out' : 'in'} ${position.name}';
          expect(otherTop, round, reason: reason);
          expect(otherBottom, round, reason: reason);
          switch (position) {
            case RelayBubblePosition.single:
              expect(senderTop, round, reason: reason);
              expect(senderBottom, baton, reason: reason);
            case RelayBubblePosition.first:
              expect(senderTop, round, reason: reason);
              expect(senderBottom, joined, reason: reason);
            case RelayBubblePosition.middle:
              expect(senderTop, round, reason: reason);
              expect(senderBottom, joined, reason: reason);
            case RelayBubblePosition.last:
              expect(senderTop, round, reason: reason);
              expect(senderBottom, baton, reason: reason);
          }
        }
      }
    });

    test('xs inside a group, md after it (UID-004)', () {
      expect(RelayMessageBubble.spacingAfter(RelayBubblePosition.first), 4);
      expect(RelayMessageBubble.spacingAfter(RelayBubblePosition.middle), 4);
      expect(RelayMessageBubble.spacingAfter(RelayBubblePosition.last), 12);
      expect(RelayMessageBubble.spacingAfter(RelayBubblePosition.single), 12);
    });

    testWidgets('outgoing is ember on the end, incoming neutral on the start', (
      tester,
    ) async {
      await tester.pumpWidget(
        harness(
          Column(
            children: [
              bubble(key: const Key('out')),
              bubble(key: const Key('in'), outgoing: false),
            ],
          ),
        ),
      );
      final semantic = RelaySemanticColors.of(
        tester.element(find.byType(Column).first),
      );
      Color colorOf(String key) =>
          (tester
                      .widget<Container>(
                        find
                            .descendant(
                              of: find.byKey(Key(key)),
                              matching: find.byType(Container),
                            )
                            .first,
                      )
                      .decoration!
                  as BoxDecoration)
              .color!;
      expect(colorOf('out'), semantic.bubbleOutgoing);
      expect(colorOf('in'), semantic.bubbleIncoming);
      Rect bodyOf(String key) => tester.getRect(
        find
            .descendant(
              of: find.byKey(Key(key)),
              matching: find.byType(Container),
            )
            .first,
      );
      expect(bodyOf('out').right, 800);
      expect(bodyOf('in').left, 0);
    });

    testWidgets('time and a 16 dp status icon sit inside, bottom right', (
      tester,
    ) async {
      await tester.pumpWidget(harness(bubble()));
      final body = tester.getRect(find.text('See you at noon'));
      final time = tester.getRect(find.text('14:02'));
      final status = tester.getRect(find.byType(RelayStatusIcon));
      expect(status.size, const Size.square(16));
      expect(status.left, greaterThanOrEqualTo(time.right));
      expect(time.left, greaterThanOrEqualTo(body.right));
      final bubbleRect = tester.getRect(
        find
            .descendant(
              of: find.byType(RelayMessageBubble),
              matching: find.byType(Container),
            )
            .first,
      );
      expect(bubbleRect.right - status.right, 12, reason: 'md padding');
    });

    testWidgets('incoming bubbles have no status icon', (tester) async {
      await tester.pumpWidget(harness(bubble(outgoing: false)));
      expect(find.byType(RelayStatusIcon), findsNothing);
    });

    testWidgets('failed turns bubbleFailed with a status line', (tester) async {
      var retries = 0;
      await tester.pumpWidget(
        harness(
          bubble(
            status: RelayMessageStatus.failed,
            onRetry: () => retries += 1,
          ),
        ),
      );
      final semantic = RelaySemanticColors.of(
        tester.element(find.byType(RelayMessageBubble)),
      );
      expect(decorationOf(tester).color, semantic.bubbleFailed);
      expect(find.byType(RelayStatusIcon), findsNothing);
      final line = tester.getRect(find.text('Not sent · Tap for options'));
      final icon = tester.getRect(find.byIcon(Icons.error_rounded));
      expect(icon.size, const Size.square(16));
      expect(icon.right, lessThanOrEqualTo(line.left));
      expect(
        line.top,
        greaterThan(tester.getRect(find.text('See you at noon')).bottom),
      );
      await tester.tap(find.text('See you at noon'));
      expect(retries, 1);
    });

    testWidgets('a failed bubble is a button for screen readers', (
      tester,
    ) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(
        harness(bubble(status: RelayMessageStatus.failed, onRetry: noop)),
      );
      expect(
        tester.getSemantics(find.byType(RelayMessageBubble)),
        isSemantics(
          label: 'You, 14:02, failed. See you at noon',
          isButton: true,
          hasTapAction: true,
        ),
      );
      semantics.dispose();
    });

    testWidgets('only failed outgoing bubbles retry', (tester) async {
      var retries = 0;
      await tester.pumpWidget(harness(bubble(onRetry: () => retries += 1)));
      await tester.tap(find.text('See you at noon'));
      expect(retries, 0);
    });

    testWidgets('parked says "Message removed" with no status icon', (
      tester,
    ) async {
      await tester.pumpWidget(
        harness(bubble(parked: true, status: RelayMessageStatus.read)),
      );
      final scheme = schemeOf(tester, find.byType(RelayMessageBubble));
      final text = tester.widget<Text>(find.text('Message removed'));
      expect(text.style?.fontStyle, FontStyle.italic);
      expect(text.style?.color, scheme.onSurfaceVariant);
      final icon = tester.widget<Icon>(find.byIcon(Icons.block_rounded));
      expect(icon.color, scheme.onSurfaceVariant);
      expect(find.byType(RelayStatusIcon), findsNothing);
    });

    testWidgets('screen readers hear one node: sender, time, status, text', (
      tester,
    ) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(
        harness(
          Column(
            children: [
              bubble(key: const Key('out')),
              bubble(key: const Key('in'), outgoing: false, text: 'Hi!'),
            ],
          ),
        ),
      );
      expect(
        find.bySemanticsLabel('You, 14:02, sent. See you at noon'),
        findsOneWidget,
      );
      expect(find.bySemanticsLabel('@asha, 14:02. Hi!'), findsOneWidget);
      expect(find.bySemanticsLabel('sent'), findsNothing, reason: 'icons out');
      expect(
        tester.getSemantics(find.byKey(const Key('out'))),
        isSemantics(isButton: false),
      );
      semantics.dispose();
    });

    testWidgets('long press reaches the callback', (tester) async {
      var holds = 0;
      await tester.pumpWidget(harness(bubble(onLongPress: () => holds += 1)));
      await tester.longPress(find.text('See you at noon'));
      expect(holds, 1);
    });

    testWidgets('at most 78% of the width on phones', (tester) async {
      usePhone(tester, size: const Size(400, 800));
      await tester.pumpWidget(harness(bubble(text: 'word ' * 60)));
      final width = tester
          .getSize(
            find
                .descendant(
                  of: find.byType(RelayMessageBubble),
                  matching: find.byType(Container),
                )
                .first,
          )
          .width;
      expect(width, lessThanOrEqualTo(400 * 0.78));
      expect(width, greaterThan(400 * 0.7));
    });

    testWidgets('at most 480 dp on wide screens', (tester) async {
      usePhone(tester, size: const Size(1200, 800));
      await tester.pumpWidget(harness(bubble(text: 'word ' * 120)));
      final width = tester
          .getSize(
            find
                .descendant(
                  of: find.byType(RelayMessageBubble),
                  matching: find.byType(Container),
                )
                .first,
          )
          .width;
      expect(width, 480);
    });

    testWidgets('at 200% the text wraps and the time moves under it', (
      tester,
    ) async {
      usePhone(tester);
      await tester.pumpWidget(
        harness(
          textScaler: doubleText,
          Column(
            children: [
              bubble(
                text: 'Are we still on for lunch tomorrow at the usual place?',
              ),
              bubble(
                status: RelayMessageStatus.failed,
                text: 'This one did not make it',
              ),
              bubble(outgoing: false, text: 'Yes! See you there'),
              bubble(parked: true),
            ],
          ),
        ),
      );
      expect(tester.takeException(), isNull);
      final text = tester.getRect(
        find.text('Are we still on for lunch tomorrow at the usual place?'),
      );
      final time = tester.getRect(find.text('14:02').first);
      expect(time.top, greaterThanOrEqualTo(text.bottom));
      expect(text.height, greaterThan(48), reason: 'the body wrapped');
    });
  });

  group('RelayDateChip', () {
    testWidgets('a centred pill, md margin, labelSmall text', (tester) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(harness(const RelayDateChip(label: 'Today')));
      final theme = Theme.of(tester.element(find.byType(RelayDateChip)));
      final text = tester.widget<Text>(find.text('Today'));
      expect(text.style?.fontSize, theme.textTheme.labelSmall?.fontSize);
      expect(text.style?.color, theme.colorScheme.onSurfaceVariant);
      final pill = tester.widget<Container>(
        find.ancestor(of: find.text('Today'), matching: find.byType(Container)),
      );
      final decoration = pill.decoration! as ShapeDecoration;
      expect(decoration.color, theme.colorScheme.surfaceContainerHighest);
      expect(decoration.shape, isA<StadiumBorder>());
      final chip = tester.getRect(find.byType(RelayDateChip));
      final pillRect = tester.getRect(
        find.ancestor(of: find.text('Today'), matching: find.byType(Container)),
      );
      expect(pillRect.center.dx, chip.center.dx);
      expect(pillRect.top - chip.top, 12);
      expect(find.byType(Divider), findsNothing);
      expect(
        tester.getSemantics(find.text('Today')),
        isSemantics(label: 'Today', isHeader: true),
      );
      semantics.dispose();
    });

    testWidgets('the deprecated RelayDateSeparator is a date chip', (
      tester,
    ) async {
      await tester.pumpWidget(
        // ignore: deprecated_member_use_from_same_package, deprecated_member_use
        harness(const RelayDateSeparator(label: 'Yesterday')),
      );
      expect(
        find.byWidgetPredicate((widget) => widget is RelayDateChip),
        findsOneWidget,
      );
      expect(find.text('Yesterday'), findsOneWidget);
    });
  });

  group('RelayUnreadDivider', () {
    testWidgets('a 1 dp primary line behind a primaryContainer chip', (
      tester,
    ) async {
      await tester.pumpWidget(
        harness(const RelayUnreadDivider(label: 'New messages')),
      );
      final scheme = schemeOf(tester, find.byType(RelayUnreadDivider));
      final divider = tester.widget<Divider>(find.byType(Divider));
      expect(divider.thickness, 1);
      expect(divider.color, scheme.primary);
      final chip = tester.widget<Container>(
        find.ancestor(
          of: find.text('New messages'),
          matching: find.byType(Container),
        ),
      );
      expect(
        (chip.decoration! as ShapeDecoration).color,
        scheme.primaryContainer,
      );
      expect(
        tester.getCenter(find.text('New messages')).dx,
        tester.getCenter(find.byType(Divider)).dx,
      );
    });
  });

  testWidgets('date chip and unread divider fit at 200% (UID-011)', (
    tester,
  ) async {
    usePhone(tester);
    await tester.pumpWidget(
      harness(
        textScaler: doubleText,
        const Column(
          children: [
            RelayDateChip(label: 'Wednesday, 9 December 2026'),
            RelayUnreadDivider(label: 'New messages since you left'),
          ],
        ),
      ),
    );
    expect(tester.takeException(), isNull);
  });
}
