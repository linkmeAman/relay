import 'chat_items.dart';

/// Where a bubble sits in a run of messages from the same sender
/// (`design/10` §5).
enum BubblePosition { single, first, middle, last }

/// One row of a conversation timeline (`design/14` §0).
sealed class TimelineEntry {
  const TimelineEntry();
}

/// A message and its place in its group.
final class TimelineBubble extends TimelineEntry {
  const TimelineBubble(this.item, this.position);

  final MessageItem item;
  final BubblePosition position;

  @override
  bool operator ==(Object other) =>
      other is TimelineBubble &&
      other.item == item &&
      other.position == position;

  @override
  int get hashCode => Object.hash(item, position);
}

/// The chip above the first message of a local day.
final class TimelineDateChip extends TimelineEntry {
  const TimelineDateChip(this.day);

  /// Local midnight of the day.
  final DateTime day;

  @override
  bool operator ==(Object other) =>
      other is TimelineDateChip && other.day == day;

  @override
  int get hashCode => day.hashCode;
}

/// "New messages", directly above the first unread peer message.
final class TimelineUnreadDivider extends TimelineEntry {
  const TimelineUnreadDivider();

  @override
  bool operator ==(Object other) => other is TimelineUnreadDivider;

  @override
  int get hashCode => (TimelineUnreadDivider).hashCode;
}

/// A built timeline: [entries] newest first, for a reversed list (UID-027).
class ConversationTimeline {
  const ConversationTimeline({
    required this.entries,
    required this.newestConfirmedSequence,
  });

  final List<TimelineEntry> entries;

  /// The highest sequence among loaded messages, 0 when none is confirmed;
  /// pending messages have none, so `markRead` never uses them (ADR-032).
  final int newestConfirmedSequence;

  bool get isEmpty => entries.isEmpty;
}

/// Messages of one sender closer than this stay in one group.
const Duration timelineGroupGap = Duration(minutes: 5);

/// Turns [newestFirst] messages into timeline entries (`design/14` §0).
///
/// - A group is consecutive messages of one sender, under
///   [timelineGroupGap] apart, on the same local day; a date chip or the
///   unread divider always ends it.
/// - A date chip opens every local day.
/// - The unread divider sits above the peer message with the smallest
///   sequence above [lastReadAtOpen], but only once a loaded message has a
///   sequence at or below it (the boundary is loaded), and never when
///   [lastReadAtOpen] is 0. Later pages and new messages can't move it.
///
/// The messages keep the engine's order (UIA-017); this only decorates them.
ConversationTimeline buildTimeline(
  List<MessageItem> newestFirst, {
  required int lastReadAtOpen,
}) {
  final chronological = newestFirst.reversed.toList(growable: false);
  var newestConfirmed = 0;
  var boundaryLoaded = false;
  int? firstUnread;
  for (final message in chronological) {
    final sequence = message.sequence;
    if (sequence == null) continue;
    if (sequence > newestConfirmed) newestConfirmed = sequence;
    if (sequence <= lastReadAtOpen) boundaryLoaded = true;
    if (!message.senderIsMe &&
        sequence > lastReadAtOpen &&
        (firstUnread == null || sequence < firstUnread)) {
      firstUnread = sequence;
    }
  }
  final dividerAt = lastReadAtOpen > 0 && boundaryLoaded ? firstUnread : null;

  final count = chronological.length;
  final newDay = List<bool>.filled(count, false);
  final divider = List<bool>.filled(count, false);
  final breakBefore = List<bool>.filled(count, true);
  for (var index = 0; index < count; index += 1) {
    final message = chronological[index];
    final previous = index == 0 ? null : chronological[index - 1];
    newDay[index] =
        previous == null || !_sameLocalDay(previous.sentAt, message.sentAt);
    divider[index] = dividerAt != null && message.sequence == dividerAt;
    breakBefore[index] =
        previous == null ||
        newDay[index] ||
        divider[index] ||
        previous.senderIsMe != message.senderIsMe ||
        message.sentAt.difference(previous.sentAt).abs() >= timelineGroupGap;
  }

  final entries = <TimelineEntry>[];
  for (var index = 0; index < count; index += 1) {
    final message = chronological[index];
    if (newDay[index]) entries.add(TimelineDateChip(_localDay(message.sentAt)));
    if (divider[index]) entries.add(const TimelineUnreadDivider());
    final starts = breakBefore[index];
    final ends = index == count - 1 || breakBefore[index + 1];
    final position = switch ((starts, ends)) {
      (true, true) => BubblePosition.single,
      (true, false) => BubblePosition.first,
      (false, true) => BubblePosition.last,
      (false, false) => BubblePosition.middle,
    };
    entries.add(TimelineBubble(message, position));
  }
  return ConversationTimeline(
    entries: entries.reversed.toList(growable: false),
    newestConfirmedSequence: newestConfirmed,
  );
}

DateTime _localDay(DateTime when) {
  final local = when.toLocal();
  return DateTime(local.year, local.month, local.day);
}

bool _sameLocalDay(DateTime a, DateTime b) => _localDay(a) == _localDay(b);
