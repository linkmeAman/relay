package dev.relay.app

import android.content.ActivityNotFoundException
import android.content.Intent
import dev.relay.app.updates.UpdateChannel
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel

class MainActivity : FlutterActivity() {
    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        if (BuildConfig.RELAY_UPDATE_DOWNLOADS.isNotEmpty()) {
            UpdateChannel(applicationContext, flutterEngine.dartExecutor.binaryMessenger, BuildConfig.RELAY_UPDATE_DOWNLOADS)
        }
        // Opens the user's email app from the code screens (design/13 §4.4).
        // Package visibility for the query is declared in AndroidManifest.xml.
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, MAIL_APP_CHANNEL)
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "isAvailable" -> result.success(
                        mailAppIntent().resolveActivity(packageManager) != null,
                    )
                    "open" -> result.success(openMailApp())
                    else -> result.notImplemented()
                }
            }
    }

    private fun mailAppIntent(): Intent =
        Intent.makeMainSelectorActivity(Intent.ACTION_MAIN, Intent.CATEGORY_APP_EMAIL)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

    private fun openMailApp(): Boolean =
        try {
            startActivity(mailAppIntent())
            true
        } catch (e: ActivityNotFoundException) {
            false
        }

    private companion object {
        const val MAIL_APP_CHANNEL = "relay/mail_app"
    }
}
