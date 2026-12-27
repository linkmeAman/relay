package dev.relay.app.updates

import android.app.DownloadManager
import android.content.Context
import android.net.Uri
import java.io.File

class AndroidUpdates(private val context: Context, private val prefix: String) : UpdateSystem {
    private val prefs = context.getSharedPreferences("updates", Context.MODE_PRIVATE)
    private val manager = context.getSystemService(DownloadManager::class.java)
    private val folder: File? get() = context.getExternalFilesDir(null)?.let { File(it, "updates") }
    override fun load(): State {
        return try {
            stateFromValues(prefs.all)
        } catch (_: Exception) {
            State()
        }
    }
    override fun save(state: State) {
        val editor = prefs.edit().clear()
        stateValues(state).forEach { (key, value) ->
            when (value) {
                is Boolean -> editor.putBoolean(key, value)
                is Int -> editor.putInt(key, value)
                is Long -> editor.putLong(key, value)
                is String -> editor.putString(key, value)
            }
        }
        check(editor.commit())
    }
    override fun start(offer: Offer, mobile: Boolean, title: String): Long {
        val folder = checkNotNull(folder)
        check(folder.exists() || folder.mkdirs())
        val rules = networkRules(mobile)
        val request = DownloadManager.Request(Uri.parse(prefix + "v" + offer.version + "/" + offer.name))
            .setDestinationInExternalFilesDir(context, "updates", offer.name)
            .setAllowedOverRoaming(rules.roaming).setAllowedOverMetered(rules.metered)
            .setTitle(title)
            .setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE)
        return manager.enqueue(request)
    }
    override fun remove(id: Long) { manager.remove(id) }
    override fun removeOrphans(savedId: Long) {
        requireNotNull(manager.query(DownloadManager.Query())).use { cursor ->
            val idColumn = cursor.getColumnIndexOrThrow(DownloadManager.COLUMN_ID)
            val orphans = mutableListOf<Long>()
            while (cursor.moveToNext()) {
                val id = cursor.getLong(idColumn)
                if (id != savedId) orphans.add(id)
            }
            if (orphans.isNotEmpty()) manager.remove(*orphans.toLongArray())
        }
    }
    override fun clean(name: String?) = cleanFiles(folder, name)
    override fun fileSize(name: String): Long? = folder?.let { File(it, name) }?.let { if (it.isFile) it.length() else null }
    override fun query(id: Long): DownloadStatus {
        manager.query(DownloadManager.Query().setFilterById(id)).use { c ->
            if (c == null || !c.moveToFirst()) return DownloadStatus.Nothing
            fun value(column: String) = c.getLong(c.getColumnIndexOrThrow(column))
            return when (value(DownloadManager.COLUMN_STATUS).toInt()) {
                DownloadManager.STATUS_PENDING, DownloadManager.STATUS_RUNNING -> DownloadStatus.Running(value(DownloadManager.COLUMN_BYTES_DOWNLOADED_SO_FAR), value(DownloadManager.COLUMN_TOTAL_SIZE_BYTES))
                DownloadManager.STATUS_PAUSED -> DownloadStatus.Waiting(when (value(DownloadManager.COLUMN_REASON).toInt()) {
                    DownloadManager.PAUSED_QUEUED_FOR_WIFI -> "wifi"
                    DownloadManager.PAUSED_WAITING_FOR_NETWORK -> "connection"
                    else -> "retry"
                })
                DownloadManager.STATUS_SUCCESSFUL -> DownloadStatus.Finished
                DownloadManager.STATUS_FAILED -> DownloadStatus.Failed(when (value(DownloadManager.COLUMN_REASON).toInt()) {
                    DownloadManager.ERROR_INSUFFICIENT_SPACE -> "no_room"
                    404 -> "not_found"
                    401, 403 -> "refused"
                    else -> "unknown"
                })
                else -> DownloadStatus.Nothing
            }
        }
    }
}
