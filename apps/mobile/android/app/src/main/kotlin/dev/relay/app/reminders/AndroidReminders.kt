package dev.relay.app.reminders

import android.app.AlarmManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import dev.relay.app.MainActivity
import dev.relay.app.R
import java.util.concurrent.Executors

class AndroidReminders(private val context: Context) : ReminderSystem {
    companion object {
        /** The channel and the receivers take turns here. */
        val executor = Executors.newSingleThreadExecutor()
        const val CHANNEL = "reminders"
        const val AT = "at"
        const val TEXT = "text"
        private const val NOTIFICATION = 1
        private const val TAG = "reminder:"
    }
    private val prefs = context.getSharedPreferences("reminders", Context.MODE_PRIVATE)
    private val alarms = context.getSystemService(AlarmManager::class.java)
    private val notifications = context.getSystemService(NotificationManager::class.java)

    override fun load(): Map<String, Long> = try {
        timesFromValues(prefs.all)
    } catch (_: Exception) {
        emptyMap()
    }
    override fun save(times: Map<String, Long>) {
        val editor = prefs.edit().clear()
        times.forEach { (id, at) -> editor.putLong(id, at) }
        check(editor.commit())
    }
    override fun loadAlerts(): Pair<String?, Map<String, Long>> = try {
        val values = context.getSharedPreferences("reminder_alerts", Context.MODE_PRIVATE).all
        val account = (values["account"] as? String)?.takeIf { it.isNotEmpty() }
        account to if (account == null) emptyMap() else timesFromValues(values - "account")
    } catch (_: Exception) {
        null to emptyMap()
    }
    override fun saveAlerts(account: String?, times: Map<String, Long>) {
        val editor = context.getSharedPreferences("reminder_alerts", Context.MODE_PRIVATE).edit().clear()
        if (account != null) editor.putString("account", account)
        times.forEach { (id, at) -> editor.putLong(id, at) }
        check(editor.commit())
    }

    // Naming the class makes the intent explicit, in the app that runs (the test app has another ID).
    private fun alertIntent(id: String) = Intent(context, ReminderAlarmReceiver::class.java).setAction(ALERT + id)
    private fun existing(id: String): PendingIntent? = PendingIntent.getBroadcast(context, 0, alertIntent(id),
        PendingIntent.FLAG_NO_CREATE or PendingIntent.FLAG_IMMUTABLE)
    private fun set(at: Long, alert: PendingIntent) = alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, alert)
    private fun alert(id: String, at: Long, text: String?): PendingIntent {
        val intent = alertIntent(id).putExtra(AT, at)
        if (text != null) intent.putExtra(TEXT, text)
        return checkNotNull(PendingIntent.getBroadcast(context, 0, intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE))
    }
    override fun schedule(item: Item) = set(item.at, alert(item.id, item.at, item.text))
    // An app update can leave the old PendingIntent, which still has the text; a restart never does.
    override fun restore(id: String, at: Long) = set(at, existing(id) ?: alert(id, at, null))
    override fun cancel(id: String) {
        existing(id)?.let { alarms.cancel(it); it.cancel() }
    }

    override fun show(id: String, at: Long, text: String?) {
        createChannel()
        val open = Intent(context, MainActivity::class.java).setAction(OPEN + id)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        val hidden = builder(at).setContentTitle(context.getString(R.string.reminder_label)).build()
        val notification = builder(at)
            .setContentTitle(text ?: context.getString(R.string.reminder_unknown_title))
            .setContentText(context.getString(if (text != null) R.string.reminder_label else R.string.reminder_unknown_body))
            .setVisibility(Notification.VISIBILITY_PRIVATE)
            .setPublicVersion(hidden)
            .setAutoCancel(true)
            .setContentIntent(PendingIntent.getActivity(context, 0, open,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE))
            .build()
        notifications.notify(TAG + id, NOTIFICATION, notification)
    }
    private fun builder(at: Long): Notification.Builder {
        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Notification.Builder(context, CHANNEL)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(context).setPriority(Notification.PRIORITY_HIGH).setDefaults(Notification.DEFAULT_SOUND)
        }
        return builder.setSmallIcon(R.drawable.ic_notification)
            .setColor(context.getColor(R.color.ic_launcher_background))
            .setCategory(Notification.CATEGORY_REMINDER)
            .setWhen(at).setShowWhen(true)
    }
    private fun createChannel() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val channel = NotificationChannel(CHANNEL, context.getString(R.string.reminder_channel), NotificationManager.IMPORTANCE_HIGH)
        channel.lockscreenVisibility = Notification.VISIBILITY_PRIVATE
        notifications.createNotificationChannel(channel)
    }
    override fun shown(): Set<String> = notifications.activeNotifications
        .filter { it.id == NOTIFICATION }
        .mapNotNull { it.tag?.takeIf { tag -> tag.startsWith(TAG) }?.removePrefix(TAG) }
        .toSet()
    override fun dismiss(id: String) = notifications.cancel(TAG + id, NOTIFICATION)

    /** The user can also turn off only the channel for reminders. */
    fun channelOff(): Boolean = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O &&
        notifications.getNotificationChannel(CHANNEL)?.importance == NotificationManager.IMPORTANCE_NONE
    fun on(): Boolean = notifications.areNotificationsEnabled() && !channelOff()
}
