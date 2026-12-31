package dev.relay.app.reminders

import android.Manifest
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel

class ReminderChannel(private val activity: Activity, messenger: BinaryMessenger, private val opened: Opened) {
    private companion object {
        const val REQUEST = 7401
        const val REFUSED = "refused"
    }
    private val main = Handler(Looper.getMainLooper())
    private val system = AndroidReminders(activity.applicationContext)
    private val reminders = Reminders(system, System::currentTimeMillis)
    // Apart from the file of the alarms, which keeps only IDs and times.
    private val answers = activity.getSharedPreferences("reminder_permission", Context.MODE_PRIVATE)
    private val waiting = mutableListOf<MethodChannel.Result>()
    private val channel = MethodChannel(messenger, "relay/reminders")

    init {
        channel.setMethodCallHandler { call, result ->
            when (call.method) {
                "sync" -> inBackground(result) { reminders.sync(call.argument<String>("account")!!, items(call)) }
                "clear" -> inBackground(result) { reminders.clear() }
                "permission" -> result.success(permission())
                "requestPermission" -> request(result)
                "openSettings" -> result.success(openSettings())
                "takeOpened" -> result.success(opened.take())
                else -> result.notImplemented()
            }
        }
    }

    private fun items(call: MethodCall): List<Item> = call.argument<List<Map<*, *>>>("items")!!.map {
        Item(it["id"] as String, (it["at"] as Number).toLong(), it["text"] as String)
    }
    private fun inBackground(result: MethodChannel.Result, action: () -> Unit) = AndroidReminders.executor.execute {
        try {
            action()
            main.post { result.success(true) }
        } catch (_: Exception) {
            main.post { result.error("reminders_failed", null, null) }
        }
    }

    /** Tells Dart that a tap waits in [opened]; Dart then takes it. */
    fun tapped() = channel.invokeMethod("opened", null)

    private val asks = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
    private fun held() = !asks ||
        activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
    private fun permission(): String {
        val held = held()
        val canExplain = asks && activity.shouldShowRequestPermissionRationale(Manifest.permission.POST_NOTIFICATIONS)
        val refused = answers.getBoolean(REFUSED, false)
        // Android does not tell "never asked" from "refused for good"; the step in between does.
        if ((canExplain || held) && refused != canExplain) answers.edit().putBoolean(REFUSED, canExplain).apply()
        return permissionState(system.on(), asks, held, canExplain, refused)
    }
    private fun answer() = if (permission() == "granted") "granted" else "denied"
    private fun request(result: MethodChannel.Result) {
        // With the permission held only the settings can help. Refused for good, Android answers by itself.
        if (held()) return result.success(answer())
        permission()
        waiting.add(result)
        if (waiting.size == 1) activity.requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), REQUEST)
    }
    fun permissionAnswered(requestCode: Int) {
        if (requestCode != REQUEST) return
        val answer = answer()
        waiting.toList().also { waiting.clear() }.forEach { it.success(answer) }
    }

    private fun openSettings(): Boolean {
        val intent = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Intent(if (system.channelOff()) Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS else Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                .putExtra(Settings.EXTRA_APP_PACKAGE, activity.packageName)
                .putExtra(Settings.EXTRA_CHANNEL_ID, AndroidReminders.CHANNEL)
        } else {
            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", activity.packageName, null))
        }
        return try {
            activity.startActivity(intent)
            true
        } catch (_: ActivityNotFoundException) {
            false
        }
    }
}
