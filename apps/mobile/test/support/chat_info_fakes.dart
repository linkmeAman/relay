import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/features/chat/data/chat_models.dart';

import 'chat_fakes.dart';

/// A chat repository whose stored summaries a test can hold back or break.
class SummaryChatRepository extends FakeChatRepository {
  /// When set, reading a summary waits for it.
  Completer<void>? summaryGate;

  /// When set, reading a summary fails with it.
  Object? summaryFailure;

  @override
  Future<ConversationSummary?> conversation(String conversationId) async {
    await summaryGate?.future;
    if (summaryFailure case final failure?) throw failure;
    return super.conversation(conversationId);
  }
}

/// Every watch of a summary is a stream that the test feeds.
class ScriptedSummaryRepository extends FakeChatRepository {
  final List<StreamController<ConversationSummary?>> watches = [];

  @override
  Stream<ConversationSummary?> watchConversation(String conversationId) {
    final watch = StreamController<ConversationSummary?>();
    watches.add(watch);
    return watch.stream;
  }
}

/// Collects what the test copies. With [refuse] the platform answers with an
/// error, and with [gate] it answers only when that completes.
List<String> captureClipboard(
  WidgetTester tester, {
  bool refuse = false,
  Completer<void>? gate,
}) {
  final copied = <String>[];
  final messenger = tester.binding.defaultBinaryMessenger;
  messenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
    if (call.method != 'Clipboard.setData') return null;
    await gate?.future;
    if (refuse) throw PlatformException(code: 'clipboard');
    copied.add((call.arguments as Map)['text'] as String);
    return null;
  });
  addTearDown(
    () => messenger.setMockMethodCallHandler(SystemChannels.platform, null),
  );
  return copied;
}

/// The longest username, in the widest letters.
final String widestHandle = 'm' * 32;
