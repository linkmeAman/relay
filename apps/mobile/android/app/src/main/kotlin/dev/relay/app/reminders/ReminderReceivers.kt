package dev.relay.app.reminders

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/** Runs on the executor of the channel, so an alarm and a sync never overlap. */
private fun BroadcastReceiver.work(context: Context, action: (Reminders) -> Unit) {
    val app = context.applicationContext
    val pending = goAsync()
    AndroidReminders.executor.execute {
        try {
            action(Reminders(AndroidReminders(app), System::currentTimeMillis))
        } catch (_: Exception) {
            // Nothing to tell and nothing to log (SEC-001); the next sync sets the alarms again.
        } finally {
            pending.finish()
        }
    }
}

/** An alarm went off. */
class ReminderAlarmReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val id = idFromAction(ALERT, intent.action) ?: return
        val at = intent.getLongExtra(AndroidReminders.AT, 0)
        val text = intent.getStringExtra(AndroidReminders.TEXT)
        work(context) { it.fired(id, at, text) }
    }
}

/** Android forgets alarms at a restart. */
class ReminderRestartReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_BOOT_COMPLETED && intent.action != Intent.ACTION_MY_PACKAGE_REPLACED) return
        work(context) { it.restart() }
    }
}
