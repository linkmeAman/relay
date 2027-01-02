# Pictures of the app

The pages of the Relay app, for reference, without the start and start-up error pages and the
list of licences. All names, messages and addresses are made up.

These are the golden baselines of the page tests: Mobile CI compares them with the real app, so
a picture here always shows the current design. Other sizes, large text and the open keyboard are
in the same folders.

This file is generated. After a change of the design run, from the repository root:

```sh
(cd apps/mobile && bash tool/linux-goldens.sh)
python3 docs/governance/enforcement/scripts/check_screenshots.py --write
```

## Sign-up and sign-in

<table>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/auth/presentation/goldens/screens/light_code_entry_392x800.png" width="180" alt="Code entry, light"><br>Code entry, light</td>
<td align="center"><img src="../../apps/mobile/test/features/auth/presentation/goldens/screens/dark_code_entry_392x800.png" width="180" alt="Code entry, dark"><br>Code entry, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/auth/presentation/goldens/screens/light_forgot_password_392x800.png" width="180" alt="Forgot password, light"><br>Forgot password, light</td>
<td align="center"><img src="../../apps/mobile/test/features/auth/presentation/goldens/screens/dark_forgot_password_392x800.png" width="180" alt="Forgot password, dark"><br>Forgot password, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/auth/presentation/goldens/screens/light_reset_password_392x800.png" width="180" alt="Reset password, light"><br>Reset password, light</td>
<td align="center"><img src="../../apps/mobile/test/features/auth/presentation/goldens/screens/dark_reset_password_392x800.png" width="180" alt="Reset password, dark"><br>Reset password, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/auth/presentation/goldens/screens/light_restore_392x800.png" width="180" alt="Restore, light"><br>Restore, light</td>
<td align="center"><img src="../../apps/mobile/test/features/auth/presentation/goldens/screens/dark_restore_392x800.png" width="180" alt="Restore, dark"><br>Restore, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/auth/presentation/goldens/screens/light_sign_in_392x800.png" width="180" alt="Sign in, light"><br>Sign in, light</td>
<td align="center"><img src="../../apps/mobile/test/features/auth/presentation/goldens/screens/dark_sign_in_392x800.png" width="180" alt="Sign in, dark"><br>Sign in, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/auth/presentation/goldens/screens/light_sign_up_392x800.png" width="180" alt="Sign up, light"><br>Sign up, light</td>
<td align="center"><img src="../../apps/mobile/test/features/auth/presentation/goldens/screens/dark_sign_up_392x800.png" width="180" alt="Sign up, dark"><br>Sign up, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/auth/presentation/goldens/screens/light_update_required_392x800.png" width="180" alt="Update required, light"><br>Update required, light</td>
<td align="center"><img src="../../apps/mobile/test/features/auth/presentation/goldens/screens/dark_update_required_392x800.png" width="180" alt="Update required, dark"><br>Update required, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/auth/presentation/goldens/screens/light_verify_email_392x800.png" width="180" alt="Verify email, light"><br>Verify email, light</td>
<td align="center"><img src="../../apps/mobile/test/features/auth/presentation/goldens/screens/dark_verify_email_392x800.png" width="180" alt="Verify email, dark"><br>Verify email, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/auth/presentation/goldens/screens/light_welcome_392x800.png" width="180" alt="Welcome, light"><br>Welcome, light</td>
<td align="center"><img src="../../apps/mobile/test/features/auth/presentation/goldens/screens/dark_welcome_392x800.png" width="180" alt="Welcome, dark"><br>Welcome, dark</td>
</tr>
</table>

## Chats

<table>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_blocked_people_392x800.png" width="180" alt="Blocked people, light"><br>Blocked people, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_blocked_people_392x800.png" width="180" alt="Blocked people, dark"><br>Blocked people, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_chat_info_392x800.png" width="180" alt="Chat info, light"><br>Chat info, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_chat_info_392x800.png" width="180" alt="Chat info, dark"><br>Chat info, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_chat_info_deleted_392x800.png" width="180" alt="Chat info deleted, light"><br>Chat info deleted, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_chat_info_deleted_392x800.png" width="180" alt="Chat info deleted, dark"><br>Chat info deleted, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_chat_info_no_date_392x800.png" width="180" alt="Chat info no date, light"><br>Chat info no date, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_chat_info_no_date_392x800.png" width="180" alt="Chat info no date, dark"><br>Chat info no date, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_chat_info_report_392x800.png" width="180" alt="Chat info report, light"><br>Chat info report, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_chat_info_report_392x800.png" width="180" alt="Chat info report, dark"><br>Chat info report, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_chat_options_392x800.png" width="180" alt="Chat options, light"><br>Chat options, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_chat_options_392x800.png" width="180" alt="Chat options, dark"><br>Chat options, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_chat_options_report_392x800.png" width="180" alt="Chat options report, light"><br>Chat options report, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_chat_options_report_392x800.png" width="180" alt="Chat options report, dark"><br>Chat options report, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_chats_392x800.png" width="180" alt="Chats, light"><br>Chats, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_chats_392x800.png" width="180" alt="Chats, dark"><br>Chats, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_chats_deleted_392x800.png" width="180" alt="Chats deleted, light"><br>Chats deleted, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_chats_deleted_392x800.png" width="180" alt="Chats deleted, dark"><br>Chats deleted, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_chats_draft_392x800.png" width="180" alt="Chats draft, light"><br>Chats draft, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_chats_draft_392x800.png" width="180" alt="Chats draft, dark"><br>Chats draft, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_chats_empty_392x800.png" width="180" alt="Chats empty, light"><br>Chats empty, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_chats_empty_392x800.png" width="180" alt="Chats empty, dark"><br>Chats empty, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_conversation_392x800.png" width="180" alt="Conversation, light"><br>Conversation, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_conversation_392x800.png" width="180" alt="Conversation, dark"><br>Conversation, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_conversation_deleted_392x800.png" width="180" alt="Conversation deleted, light"><br>Conversation deleted, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_conversation_deleted_392x800.png" width="180" alt="Conversation deleted, dark"><br>Conversation deleted, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_conversation_not_saved_392x800.png" width="180" alt="Conversation not saved, light"><br>Conversation not saved, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_conversation_not_saved_392x800.png" width="180" alt="Conversation not saved, dark"><br>Conversation not saved, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_conversation_saved_392x800.png" width="180" alt="Conversation saved, light"><br>Conversation saved, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_conversation_saved_392x800.png" width="180" alt="Conversation saved, dark"><br>Conversation saved, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_conversation_send_unanswered_392x800.png" width="180" alt="Conversation send unanswered, light"><br>Conversation send unanswered, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_conversation_send_unanswered_392x800.png" width="180" alt="Conversation send unanswered, dark"><br>Conversation send unanswered, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_conversation_too_long_to_keep_392x800.png" width="180" alt="Conversation too long to keep, light"><br>Conversation too long to keep, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_conversation_too_long_to_keep_392x800.png" width="180" alt="Conversation too long to keep, dark"><br>Conversation too long to keep, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_conversation_unreadable_392x800.png" width="180" alt="Conversation unreadable, light"><br>Conversation unreadable, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_conversation_unreadable_392x800.png" width="180" alt="Conversation unreadable, dark"><br>Conversation unreadable, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_message_options_save_392x800.png" width="180" alt="Message options save, light"><br>Message options save, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_message_options_save_392x800.png" width="180" alt="Message options save, dark"><br>Message options save, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_new_chat_392x800.png" width="180" alt="New chat, light"><br>New chat, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_new_chat_392x800.png" width="180" alt="New chat, dark"><br>New chat, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_new_chat_idle_392x800.png" width="180" alt="New chat idle, light"><br>New chat idle, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_new_chat_idle_392x800.png" width="180" alt="New chat idle, dark"><br>New chat idle, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_new_chat_not_found_392x800.png" width="180" alt="New chat not found, light"><br>New chat not found, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_new_chat_not_found_392x800.png" width="180" alt="New chat not found, dark"><br>New chat not found, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_report_explained_392x800.png" width="180" alt="Report explained, light"><br>Report explained, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_report_explained_392x800.png" width="180" alt="Report explained, dark"><br>Report explained, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_report_not_confirmed_392x800.png" width="180" alt="Report not confirmed, light"><br>Report not confirmed, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_report_not_confirmed_392x800.png" width="180" alt="Report not confirmed, dark"><br>Report not confirmed, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_report_reasons_392x800.png" width="180" alt="Report reasons, light"><br>Report reasons, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_report_reasons_392x800.png" width="180" alt="Report reasons, dark"><br>Report reasons, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_report_sent_blocked_392x800.png" width="180" alt="Report sent blocked, light"><br>Report sent blocked, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_report_sent_blocked_392x800.png" width="180" alt="Report sent blocked, dark"><br>Report sent blocked, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_report_sent_not_blocked_392x800.png" width="180" alt="Report sent not blocked, light"><br>Report sent not blocked, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_report_sent_not_blocked_392x800.png" width="180" alt="Report sent not blocked, dark"><br>Report sent not blocked, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_saved_messages_392x800.png" width="180" alt="Saved messages, light"><br>Saved messages, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_saved_messages_392x800.png" width="180" alt="Saved messages, dark"><br>Saved messages, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_saved_messages_empty_392x800.png" width="180" alt="Saved messages empty, light"><br>Saved messages empty, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_saved_messages_empty_392x800.png" width="180" alt="Saved messages empty, dark"><br>Saved messages empty, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_saved_messages_nothing_found_392x800.png" width="180" alt="Saved messages nothing found, light"><br>Saved messages nothing found, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_saved_messages_nothing_found_392x800.png" width="180" alt="Saved messages nothing found, dark"><br>Saved messages nothing found, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/light_saved_messages_unavailable_392x800.png" width="180" alt="Saved messages unavailable, light"><br>Saved messages unavailable, light</td>
<td align="center"><img src="../../apps/mobile/test/features/chat/presentation/goldens/screens/dark_saved_messages_unavailable_392x800.png" width="180" alt="Saved messages unavailable, dark"><br>Saved messages unavailable, dark</td>
</tr>
</table>

## Campfire puzzles

<table>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/light_campfire_board_392x800.png" width="180" alt="Campfire board, light"><br>Campfire board, light</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/dark_campfire_board_392x800.png" width="180" alt="Campfire board, dark"><br>Campfire board, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/light_campfire_error_392x800.png" width="180" alt="Campfire error, light"><br>Campfire error, light</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/dark_campfire_error_392x800.png" width="180" alt="Campfire error, dark"><br>Campfire error, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/light_campfire_help_392x800.png" width="180" alt="Campfire help, light"><br>Campfire help, light</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/dark_campfire_help_392x800.png" width="180" alt="Campfire help, dark"><br>Campfire help, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/light_campfire_hint_392x800.png" width="180" alt="Campfire hint, light"><br>Campfire hint, light</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/dark_campfire_hint_392x800.png" width="180" alt="Campfire hint, dark"><br>Campfire hint, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/light_campfire_large_board_392x800.png" width="180" alt="Campfire large board, light"><br>Campfire large board, light</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/dark_campfire_large_board_392x800.png" width="180" alt="Campfire large board, dark"><br>Campfire large board, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/light_campfire_mistake_392x800.png" width="180" alt="Campfire mistake, light"><br>Campfire mistake, light</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/dark_campfire_mistake_392x800.png" width="180" alt="Campfire mistake, dark"><br>Campfire mistake, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/light_campfire_night_clear_392x800.png" width="180" alt="Campfire night clear, light"><br>Campfire night clear, light</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/dark_campfire_night_clear_392x800.png" width="180" alt="Campfire night clear, dark"><br>Campfire night clear, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/light_campfire_night_rain_392x800.png" width="180" alt="Campfire night rain, light"><br>Campfire night rain, light</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/dark_campfire_night_rain_392x800.png" width="180" alt="Campfire night rain, dark"><br>Campfire night rain, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/light_campfire_night_smoke_392x800.png" width="180" alt="Campfire night smoke, light"><br>Campfire night smoke, light</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/dark_campfire_night_smoke_392x800.png" width="180" alt="Campfire night smoke, dark"><br>Campfire night smoke, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/light_campfire_night_wind_392x800.png" width="180" alt="Campfire night wind, light"><br>Campfire night wind, light</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/dark_campfire_night_wind_392x800.png" width="180" alt="Campfire night wind, dark"><br>Campfire night wind, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/light_campfire_practice_392x800.png" width="180" alt="Campfire practice, light"><br>Campfire practice, light</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/dark_campfire_practice_392x800.png" width="180" alt="Campfire practice, dark"><br>Campfire practice, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/light_campfire_share_392x800.png" width="180" alt="Campfire share, light"><br>Campfire share, light</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/dark_campfire_share_392x800.png" width="180" alt="Campfire share, dark"><br>Campfire share, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/light_campfire_solved_392x800.png" width="180" alt="Campfire solved, light"><br>Campfire solved, light</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/dark_campfire_solved_392x800.png" width="180" alt="Campfire solved, dark"><br>Campfire solved, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/light_fireside_both_392x800.png" width="180" alt="Fireside both, light"><br>Fireside both, light</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/dark_fireside_both_392x800.png" width="180" alt="Fireside both, dark"><br>Fireside both, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/light_fireside_sheet_392x800.png" width="180" alt="Fireside sheet, light"><br>Fireside sheet, light</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/dark_fireside_sheet_392x800.png" width="180" alt="Fireside sheet, dark"><br>Fireside sheet, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/light_fireside_theirs_392x800.png" width="180" alt="Fireside theirs, light"><br>Fireside theirs, light</td>
<td align="center"><img src="../../apps/mobile/test/features/campfire/presentation/goldens/screens/dark_fireside_theirs_392x800.png" width="180" alt="Fireside theirs, dark"><br>Fireside theirs, dark</td>
</tr>
</table>

## Reminders

<table>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/reminders/presentation/goldens/screens/light_reminders_392x800.png" width="180" alt="Reminders, light"><br>Reminders, light</td>
<td align="center"><img src="../../apps/mobile/test/features/reminders/presentation/goldens/screens/dark_reminders_392x800.png" width="180" alt="Reminders, dark"><br>Reminders, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/reminders/presentation/goldens/screens/light_reminders_done_open_392x800.png" width="180" alt="Reminders done open, light"><br>Reminders done open, light</td>
<td align="center"><img src="../../apps/mobile/test/features/reminders/presentation/goldens/screens/dark_reminders_done_open_392x800.png" width="180" alt="Reminders done open, dark"><br>Reminders done open, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/reminders/presentation/goldens/screens/light_reminders_empty_392x800.png" width="180" alt="Reminders empty, light"><br>Reminders empty, light</td>
<td align="center"><img src="../../apps/mobile/test/features/reminders/presentation/goldens/screens/dark_reminders_empty_392x800.png" width="180" alt="Reminders empty, dark"><br>Reminders empty, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/reminders/presentation/goldens/screens/light_reminders_from_alert_392x800.png" width="180" alt="Reminders from alert, light"><br>Reminders from alert, light</td>
<td align="center"><img src="../../apps/mobile/test/features/reminders/presentation/goldens/screens/dark_reminders_from_alert_392x800.png" width="180" alt="Reminders from alert, dark"><br>Reminders from alert, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/reminders/presentation/goldens/screens/light_reminders_later_392x800.png" width="180" alt="Reminders later, light"><br>Reminders later, light</td>
<td align="center"><img src="../../apps/mobile/test/features/reminders/presentation/goldens/screens/dark_reminders_later_392x800.png" width="180" alt="Reminders later, dark"><br>Reminders later, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/reminders/presentation/goldens/screens/light_reminders_new_392x800.png" width="180" alt="Reminders new, light"><br>Reminders new, light</td>
<td align="center"><img src="../../apps/mobile/test/features/reminders/presentation/goldens/screens/dark_reminders_new_392x800.png" width="180" alt="Reminders new, dark"><br>Reminders new, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/reminders/presentation/goldens/screens/light_reminders_no_alerts_392x800.png" width="180" alt="Reminders no alerts, light"><br>Reminders no alerts, light</td>
<td align="center"><img src="../../apps/mobile/test/features/reminders/presentation/goldens/screens/dark_reminders_no_alerts_392x800.png" width="180" alt="Reminders no alerts, dark"><br>Reminders no alerts, dark</td>
</tr>
</table>

## You

<table>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/profile/presentation/goldens/screens/light_you_392x800.png" width="180" alt="You, light"><br>You, light</td>
<td align="center"><img src="../../apps/mobile/test/features/profile/presentation/goldens/screens/dark_you_392x800.png" width="180" alt="You, dark"><br>You, dark</td>
</tr>
</table>

## Settings and looks

<table>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/settings/presentation/goldens/screens/fresh_look_392x800.png" width="180" alt="Fresh look"><br>Fresh look</td>
<td align="center"><img src="../../apps/mobile/test/features/settings/presentation/goldens/screens/pop_look_392x800.png" width="180" alt="Pop look"><br>Pop look</td>
<td align="center"><img src="../../apps/mobile/test/features/settings/presentation/goldens/screens/sunset_look_392x800.png" width="180" alt="Sunset look"><br>Sunset look</td>
<td align="center"><img src="../../apps/mobile/test/features/settings/presentation/goldens/screens/light_delete_account_392x800.png" width="180" alt="Delete account, light"><br>Delete account, light</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/settings/presentation/goldens/screens/dark_delete_account_392x800.png" width="180" alt="Delete account, dark"><br>Delete account, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/settings/presentation/goldens/screens/light_settings_392x800.png" width="180" alt="Settings, light"><br>Settings, light</td>
<td align="center"><img src="../../apps/mobile/test/features/settings/presentation/goldens/screens/dark_settings_392x800.png" width="180" alt="Settings, dark"><br>Settings, dark</td>
</tr>
</table>

## Devices

<table>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/devices/presentation/goldens/screens/light_devices_392x800.png" width="180" alt="Devices, light"><br>Devices, light</td>
<td align="center"><img src="../../apps/mobile/test/features/devices/presentation/goldens/screens/dark_devices_392x800.png" width="180" alt="Devices, dark"><br>Devices, dark</td>
</tr>
</table>

## Memes

Switched off in public releases.

<table>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_answered_392x800.png" width="180" alt="Memes answered, light"><br>Memes answered, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_answered_392x800.png" width="180" alt="Memes answered, dark"><br>Memes answered, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_closed_392x800.png" width="180" alt="Memes closed, light"><br>Memes closed, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_closed_392x800.png" width="180" alt="Memes closed, dark"><br>Memes closed, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_deck_392x800.png" width="180" alt="Memes deck, light"><br>Memes deck, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_deck_392x800.png" width="180" alt="Memes deck, dark"><br>Memes deck, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_deck_end_392x800.png" width="180" alt="Memes deck end, light"><br>Memes deck end, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_deck_end_392x800.png" width="180" alt="Memes deck end, dark"><br>Memes deck end, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_deck_enough_392x800.png" width="180" alt="Memes deck enough, light"><br>Memes deck enough, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_deck_enough_392x800.png" width="180" alt="Memes deck enough, dark"><br>Memes deck enough, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_deck_enough_off_392x800.png" width="180" alt="Memes deck enough off, light"><br>Memes deck enough off, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_deck_enough_off_392x800.png" width="180" alt="Memes deck enough off, dark"><br>Memes deck enough off, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_deck_liked_392x800.png" width="180" alt="Memes deck liked, light"><br>Memes deck liked, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_deck_liked_392x800.png" width="180" alt="Memes deck liked, dark"><br>Memes deck liked, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_deck_news_392x800.png" width="180" alt="Memes deck news, light"><br>Memes deck news, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_deck_news_392x800.png" width="180" alt="Memes deck news, dark"><br>Memes deck news, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_introduction_392x800.png" width="180" alt="Memes introduction, light"><br>Memes introduction, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_introduction_392x800.png" width="180" alt="Memes introduction, dark"><br>Memes introduction, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_introduction_answered_392x800.png" width="180" alt="Memes introduction answered, light"><br>Memes introduction answered, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_introduction_answered_392x800.png" width="180" alt="Memes introduction answered, dark"><br>Memes introduction answered, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_introduction_nobody_392x800.png" width="180" alt="Memes introduction nobody, light"><br>Memes introduction nobody, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_introduction_nobody_392x800.png" width="180" alt="Memes introduction nobody, dark"><br>Memes introduction nobody, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_introduction_not_now_392x800.png" width="180" alt="Memes introduction not now, light"><br>Memes introduction not now, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_introduction_not_now_392x800.png" width="180" alt="Memes introduction not now, dark"><br>Memes introduction not now, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_join_about_392x800.png" width="180" alt="Memes join about, light"><br>Memes join about, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_join_about_392x800.png" width="180" alt="Memes join about, dark"><br>Memes join about, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_join_birth_392x800.png" width="180" alt="Memes join birth, light"><br>Memes join birth, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_join_birth_392x800.png" width="180" alt="Memes join birth, dark"><br>Memes join birth, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_join_consent_392x800.png" width="180" alt="Memes join consent, light"><br>Memes join consent, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_join_consent_392x800.png" width="180" alt="Memes join consent, dark"><br>Memes join consent, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_match_392x800.png" width="180" alt="Memes match, light"><br>Memes match, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_match_392x800.png" width="180" alt="Memes match, dark"><br>Memes match, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_meet_392x800.png" width="180" alt="Memes meet, light"><br>Memes meet, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_meet_392x800.png" width="180" alt="Memes meet, dark"><br>Memes meet, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_newcomer_392x800.png" width="180" alt="Memes newcomer, light"><br>Memes newcomer, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_newcomer_392x800.png" width="180" alt="Memes newcomer, dark"><br>Memes newcomer, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_paused_392x800.png" width="180" alt="Memes paused, light"><br>Memes paused, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_paused_392x800.png" width="180" alt="Memes paused, dark"><br>Memes paused, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_profile_392x800.png" width="180" alt="Memes profile, light"><br>Memes profile, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_profile_392x800.png" width="180" alt="Memes profile, dark"><br>Memes profile, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_report_392x800.png" width="180" alt="Memes report, light"><br>Memes report, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_report_392x800.png" width="180" alt="Memes report, dark"><br>Memes report, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_report_sent_392x800.png" width="180" alt="Memes report sent, light"><br>Memes report sent, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_report_sent_392x800.png" width="180" alt="Memes report sent, dark"><br>Memes report sent, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_settings_392x800.png" width="180" alt="Memes settings, light"><br>Memes settings, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_settings_392x800.png" width="180" alt="Memes settings, dark"><br>Memes settings, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_settings_paused_392x800.png" width="180" alt="Memes settings paused, light"><br>Memes settings paused, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_settings_paused_392x800.png" width="180" alt="Memes settings paused, dark"><br>Memes settings paused, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_sorting_392x800.png" width="180" alt="Memes sorting, light"><br>Memes sorting, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_sorting_392x800.png" width="180" alt="Memes sorting, dark"><br>Memes sorting, dark</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_waiting_392x800.png" width="180" alt="Memes waiting, light"><br>Memes waiting, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_waiting_392x800.png" width="180" alt="Memes waiting, dark"><br>Memes waiting, dark</td>
</tr>
<tr>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/light_memes_yours_392x800.png" width="180" alt="Memes yours, light"><br>Memes yours, light</td>
<td align="center"><img src="../../apps/mobile/test/features/taste/presentation/goldens/screens/dark_memes_yours_392x800.png" width="180" alt="Memes yours, dark"><br>Memes yours, dark</td>
</tr>
</table>
