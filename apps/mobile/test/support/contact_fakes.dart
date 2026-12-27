import 'dart:async';

import 'package:relay/features/chat/data/chat_models.dart';
import 'package:relay/features/chat/data/contacts_repository.dart';
import 'package:relay/features/chat/domain/chat_report.dart';

import 'chat_fakes.dart';

const mayBlock = ContactState(
  blockedByMe: false,
  endedByMe: false,
  canBlock: true,
);
const blocked = ContactState(
  blockedByMe: true,
  endedByMe: false,
  canBlock: true,
);
const mayReport = ContactState(
  blockedByMe: false,
  endedByMe: false,
  canBlock: true,
  canReport: true,
);
const blockedMayReport = ContactState(
  blockedByMe: true,
  endedByMe: false,
  canBlock: true,
  canReport: true,
);

/// The contacts as a server would answer. A confirmed change does not touch any
/// chat: the test shows the new summary itself, so it decides when.
class FakeContactsRepository implements ContactsRepository {
  /// Every request: `block u-alice c-1` or `unblock u-bob -`.
  final List<String> changes = [];

  /// The cursors the list was read with, null for the first page.
  final List<String?> reads = [];

  /// Every report: `c-1 threat`.
  final List<String> reports = [];

  /// What the next reports get, unless [reportFailure] is thrown.
  ChatReportResult reportAnswer = const ChatReportSent(blocked: true);
  Object? reportFailure;

  /// Runs before the answer of a report.
  void Function()? onReport;

  /// The next requests wait for it.
  Completer<void>? reportGate;
  Completer<void>? changeGate;
  Completer<void>? readGate;

  /// Thrown instead of an answer.
  Object? changeFailure;
  Object? readFailure;

  /// The pages by the cursor that asks for them.
  Map<String?, BlockedPeoplePage> pages = {
    null: const BlockedPeoplePage(people: []),
  };

  @override
  Future<void> setBlocked({
    required String userId,
    String? conversationId,
    required bool blocked,
  }) async {
    changes.add(
      '${blocked ? 'block' : 'unblock'} $userId ${conversationId ?? '-'}',
    );
    await changeGate?.future;
    if (changeFailure case final failure?) throw failure;
  }

  @override
  Future<ChatReportResult> reportPerson({
    required String conversationId,
    required ChatReportReason reason,
  }) async {
    reports.add('$conversationId ${reason.name}');
    await reportGate?.future;
    if (reportFailure case final failure?) throw failure;
    onReport?.call();
    return reportAnswer;
  }

  @override
  Future<BlockedPeoplePage> blockedPeople({String? cursor}) async {
    reads.add(cursor);
    await readGate?.future;
    if (readFailure case final failure?) throw failure;
    return pages[cursor]!;
  }
}

extension ContactChanges on FakeChatRepository {
  /// The phone has stored a new summary with [contact].
  void setContact(ContactState? contact) =>
      setConversations([conversation(contact: contact)]);
}
