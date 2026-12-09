import 'package:flutter_test/flutter_test.dart';
import 'package:relay/features/chat/application/chat_items.dart';
import 'package:relay/features/chat/application/timeline_builder.dart';

MessageItem item(
  String id, {
  bool mine = false,
  required DateTime at,
  int? sequence,
  MessageState state = MessageState.sent,
}) {
  return MessageItem(
    id: id,
    clientMessageId: id,
    senderIsMe: mine,
    sentAt: at,
    state: state,
    text: id,
    sequence: sequence,
  );
}

/// The entries oldest first, as readable tokens: `chip:<day>`, `divider`,
/// `<id>:<position>`.
List<String> tokens(ConversationTimeline timeline) {
  return timeline.entries.reversed
      .map(
        (entry) => switch (entry) {
          TimelineDateChip(:final day) => 'chip:${day.month}-${day.day}',
          TimelineUnreadDivider() => 'divider',
          TimelineBubble(:final item, :final position) =>
            '${item.id}:${position.name}',
        },
      )
      .toList();
}

void main() {
  final day = DateTime(2026, 12, 9, 10);

  test('same sender within 5 minutes groups first, middle and last', () {
    // Newest first, like the repository.
    final timeline = buildTimeline([
      item('c', at: day.add(const Duration(minutes: 8)), sequence: 3),
      item('b', at: day.add(const Duration(minutes: 4)), sequence: 2),
      item('a', at: day, sequence: 1),
    ], lastReadAtOpen: 0);

    expect(tokens(timeline), ['chip:12-9', 'a:first', 'b:middle', 'c:last']);
    expect(timeline.newestConfirmedSequence, 3);
  });

  test('a gap of 5 minutes or a sender change starts a new group', () {
    final timeline = buildTimeline([
      item('d', mine: true, at: day.add(const Duration(minutes: 7))),
      item('c', at: day.add(const Duration(minutes: 6)), sequence: 3),
      item('b', at: day.add(const Duration(minutes: 5)), sequence: 2),
      item('a', at: day, sequence: 1),
    ], lastReadAtOpen: 0);

    expect(tokens(timeline), [
      'chip:12-9',
      'a:single',
      'b:first',
      'c:last',
      'd:single',
    ]);
  });

  test('a day break adds a chip and ends the group', () {
    final timeline = buildTimeline([
      item('b', at: DateTime(2026, 12, 9, 0, 1), sequence: 2),
      item('a', at: DateTime(2026, 12, 8, 23, 58), sequence: 1),
    ], lastReadAtOpen: 0);

    expect(tokens(timeline), [
      'chip:12-8',
      'a:single',
      'chip:12-9',
      'b:single',
    ]);
  });

  test(
    'the divider sits above the first unread peer message and breaks the group',
    () {
      final timeline = buildTimeline([
        item('d', at: day.add(const Duration(minutes: 3)), sequence: 4),
        item('c', at: day.add(const Duration(minutes: 2)), sequence: 3),
        item(
          'b',
          mine: true,
          at: day.add(const Duration(minutes: 1)),
          sequence: 2,
        ),
        item('a', at: day, sequence: 1),
      ], lastReadAtOpen: 1);

      // b is mine, so the first unread is c, even though b is above 1.
      expect(tokens(timeline), [
        'chip:12-9',
        'a:single',
        'b:single',
        'divider',
        'c:first',
        'd:last',
      ]);
    },
  );

  test('no divider when everything is new or the boundary is not loaded', () {
    final messages = [
      item('b', at: day.add(const Duration(minutes: 1)), sequence: 11),
      item('a', at: day, sequence: 10),
    ];

    expect(
      buildTimeline(messages, lastReadAtOpen: 0).entries,
      isNot(contains(const TimelineUnreadDivider())),
    );
    // Read up to 5, but the oldest loaded is 10: the boundary isn't loaded.
    expect(
      buildTimeline(messages, lastReadAtOpen: 5).entries,
      isNot(contains(const TimelineUnreadDivider())),
    );
  });

  test('incoming messages after open do not move the divider', () {
    final opened = [
      item('b', at: day.add(const Duration(minutes: 1)), sequence: 2),
      item('a', at: day, sequence: 1),
    ];
    final later = [
      item('c', at: day.add(const Duration(minutes: 2)), sequence: 3),
      ...opened,
    ];

    expect(tokens(buildTimeline(opened, lastReadAtOpen: 1)), [
      'chip:12-9',
      'a:single',
      'divider',
      'b:single',
    ]);
    expect(tokens(buildTimeline(later, lastReadAtOpen: 1)), [
      'chip:12-9',
      'a:single',
      'divider',
      'b:first',
      'c:last',
    ]);
  });

  test('an older page that reaches the boundary shows the divider, and more '
      'pages keep it in place', () {
    final firstPage = [
      item('d', at: day.add(const Duration(minutes: 30)), sequence: 4),
      item('c', at: day.add(const Duration(minutes: 20)), sequence: 3),
    ];
    final secondPage = [
      ...firstPage,
      item('b', at: day.add(const Duration(minutes: 10)), sequence: 2),
    ];
    final thirdPage = [...secondPage, item('a', at: day, sequence: 1)];

    expect(
      buildTimeline(firstPage, lastReadAtOpen: 2).entries,
      isNot(contains(const TimelineUnreadDivider())),
    );
    expect(tokens(buildTimeline(secondPage, lastReadAtOpen: 2)), [
      'chip:12-9',
      'b:single',
      'divider',
      'c:single',
      'd:single',
    ]);
    expect(tokens(buildTimeline(thirdPage, lastReadAtOpen: 2)), [
      'chip:12-9',
      'a:single',
      'b:single',
      'divider',
      'c:single',
      'd:single',
    ]);
  });

  test('pending messages have no sequence and never count as confirmed', () {
    final timeline = buildTimeline([
      item(
        'p',
        mine: true,
        at: day.add(const Duration(minutes: 1)),
        state: MessageState.pending,
      ),
      item('a', at: day, sequence: 7),
    ], lastReadAtOpen: 0);

    expect(timeline.newestConfirmedSequence, 7);
    expect(tokens(timeline), ['chip:12-9', 'a:single', 'p:single']);
  });

  test('an empty history builds an empty timeline', () {
    final timeline = buildTimeline(const [], lastReadAtOpen: 3);
    expect(timeline.isEmpty, isTrue);
    expect(timeline.newestConfirmedSequence, 0);
  });
}
