package dev.relay.app.updates

import android.content.Context
import android.os.Build
import android.os.Handler
import android.os.Looper
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.MethodChannel
import java.util.concurrent.Executors

class UpdateChannel(context: Context, messenger: BinaryMessenger, prefix: String) {
    companion object {
        val executor = Executors.newSingleThreadExecutor()
    }
    private val main = Handler(Looper.getMainLooper())
    private val updates = Updates(AndroidUpdates(context, prefix), System::currentTimeMillis) {
        @Suppress("DEPRECATION")
        context.packageManager.getPackageInfo(context.packageName, 0).versionCode
    }
    init {
        MethodChannel(messenger, "relay/updates").setMethodCallHandler { call, result ->
            executor.execute {
                try {
                    val args = call.arguments as? Map<*, *> ?: emptyMap<Any, Any>()
                    fun offer(): Offer = Offer((args["build"] as Number).toInt(), args["version"] as String,
                        args["name"] as String, (args["size"] as Number).toLong(), args["sha256"] as String)
                    val answer: Any? = when (call.method) {
                        "readState" -> updates.read().wire()
                        "offerSeen" -> { updates.seen(offer()); null }
                        "offerWithdrawn" -> { updates.withdrawn(); null }
                        "download" -> updates.download(offer(), args["mobileDataAgreed"] == true, args["title"] as String)
                        "cancel" -> { updates.cancel(); null }
                        "later" -> { updates.later((args["build"] as Number).toInt()); null }
                        "deviceInfo" -> mapOf("build" to context.packageManager.getPackageInfo(context.packageName, 0).versionCode,
                            "sdk" to Build.VERSION.SDK_INT, "abis" to Build.SUPPORTED_ABIS.toList())
                        else -> { main.post { result.notImplemented() }; return@execute }
                    }
                    main.post { result.success(answer) }
                } catch (_: Exception) {
                    main.post { result.error("update_failed", null, null) }
                }
            }
        }
    }
}
private fun Answer.wire(): Map<String, Any> {
    val result = mutableMapOf<String, Any>("later" to later)
    offer?.let { result.putAll(mapOf("build" to it.build, "version" to it.version, "name" to it.name, "size" to it.size, "sha256" to it.sha256)) }
    when (val d = download) {
        DownloadStatus.Nothing -> result["status"] = "nothing"
        is DownloadStatus.Running -> result.putAll(mapOf("status" to "running", "bytes" to d.bytes, "total" to d.total))
        is DownloadStatus.Waiting -> result.putAll(mapOf("status" to "waiting", "reason" to d.reason))
        DownloadStatus.Finished -> result["status"] = "finished"
        is DownloadStatus.Failed -> result.putAll(mapOf("status" to "failed", "reason" to d.reason))
    }
    return result
}
