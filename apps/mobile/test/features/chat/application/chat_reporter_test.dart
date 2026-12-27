import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:relay/core/errors/relay_failure.dart';
import 'package:relay/features/chat/application/chat_reporter.dart';
import 'package:relay/features/chat/data/contacts_repository.dart';
import 'package:relay/features/chat/domain/chat_report.dart';

import '../../../support/contact_fakes.dart';

void main() {
  test('it passes the chat, the reason and the answer on', () async {
    final contacts = FakeContactsRepository();
    for (final answer in <ChatReportResult>[
      const ChatReportSent(blocked: true),
      const ChatReportSent(blocked: false),
      for (final problem in ChatReportProblem.values)
        ChatReportNotConfirmed(problem),
    ]) {
      contacts.reportAnswer = answer;
      expect(
        await ChatReporter(contacts).report('c-1', ChatReportReason.other),
        answer,
      );
    }
    expect(contacts.reports.toSet(), {'c-1 other'});
  });

  test('no error counts as sent, and each gets its own words', () async {
    final contacts = FakeContactsRepository();
    for (final (error, problem) in [
      for (final code in RelayErrorCode.values)
        (
          RelayFailure(code) as Object,
          switch (code) {
            RelayErrorCode.network ||
            RelayErrorCode.internal ||
            RelayErrorCode.unknown => ChatReportProblem.unclear,
            RelayErrorCode.rateLimited => ChatReportProblem.tooMany,
            RelayErrorCode.notFound => ChatReportProblem.chatGone,
            RelayErrorCode.unauthorized ||
            RelayErrorCode.tokenReused ||
            RelayErrorCode.notSignedIn => ChatReportProblem.sessionEnded,
            _ => ChatReportProblem.refused,
          },
        ),
      (StateError('anything else'), ChatReportProblem.unclear),
    ]) {
      contacts.reportFailure = error;
      expect(
        await ChatReporter(contacts).report('c-1', ChatReportReason.spam),
        ChatReportNotConfirmed(problem),
        reason: '$error',
      );
    }
  });

  test('it stays with the account it was read for', () async {
    final account = NotifierProvider<_Account, int>(_Account.new);
    final accounts = [FakeContactsRepository(), FakeContactsRepository()];
    final providers = ProviderContainer.test(
      overrides: [
        contactsRepositoryProvider.overrideWith(
          (ref) => accounts[ref.watch(account)],
        ),
      ],
    );
    final first = providers.read(chatReporterProvider);
    expect(providers.read(chatReporterProvider), same(first));
    providers.read(account.notifier).next();
    expect(providers.read(chatReporterProvider), isNot(same(first)));
    await first.report('c-1', ChatReportReason.spam);
    expect(accounts[0].reports, hasLength(1));
    expect(accounts[1].reports, isEmpty);
  });
}

class _Account extends Notifier<int> {
  @override
  int build() => 0;

  void next() => state += 1;
}
