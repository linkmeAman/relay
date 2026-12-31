/// The Reminders page. The router in `app/` builds it above the bottom bar.
abstract final class RemindersRoutes {
  static const String name = 'reminders';
  static const String path = '/reminders';

  /// The query parameter with the reminder whose alert was tapped.
  static const String openParam = 'open';
}
