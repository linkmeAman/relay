package dev.relay.app.updates

import java.io.File

const val DAY = 24 * 60 * 60 * 1000L

data class Offer(val build: Int, val version: String, val name: String, val size: Long, val sha256: String) {
    fun valid(): Boolean = build in 1..999 && version.length <= 32 &&
        Regex("[0-9]+\\.[0-9]+\\.[0-9]+(-[A-Za-z0-9.-]+)?").matches(version) &&
        ".." !in version && ".." !in name &&
        listOf("", "-arm64-v8a", "-armeabi-v7a", "-x86_64").any { name == "relay-v$version-android$it.apk" } &&
        size in 1L..314572800L && Regex("[0-9a-f]{64}").matches(sha256)
}

data class State(val offer: Offer? = null, val confirmed: Long = 0, val laterBuild: Int = 0,
                 val laterUntil: Long = 0, val downloadId: Long = 0, val lastResult: String = "")

fun stateValues(s: State): Map<String, Any> = mapOf(
    "hasOffer" to (s.offer != null), "build" to (s.offer?.build ?: 0),
    "version" to (s.offer?.version ?: ""), "name" to (s.offer?.name ?: ""),
    "size" to (s.offer?.size ?: 0L), "sha256" to (s.offer?.sha256 ?: ""),
    "confirmed" to s.confirmed, "laterBuild" to s.laterBuild, "laterUntil" to s.laterUntil,
    "downloadId" to s.downloadId, "lastResult" to s.lastResult
)

fun stateFromValues(values: Map<String, *>): State {
    val hasOffer = values["hasOffer"] as? Boolean ?: return State()
    val build = values["build"] as? Int ?: return State()
    val version = values["version"] as? String ?: return State()
    val name = values["name"] as? String ?: return State()
    val size = values["size"] as? Long ?: return State()
    val sha256 = values["sha256"] as? String ?: return State()
    val confirmed = values["confirmed"] as? Long ?: return State()
    val laterBuild = values["laterBuild"] as? Int ?: return State()
    val laterUntil = values["laterUntil"] as? Long ?: return State()
    val downloadId = values["downloadId"] as? Long ?: return State()
    val lastResult = values["lastResult"] as? String ?: return State()
    if (!hasOffer && (build != 0 || version != "" || name != "" || size != 0L || sha256 != "")) return State()
    val offer = if (hasOffer) Offer(build, version, name, size, sha256) else null
    if (offer != null && (!offer.valid() || confirmed <= 0 || downloadId < 0)) return State()
    if (offer == null && (confirmed != 0L || laterBuild != 0 || laterUntil != 0L || downloadId != 0L)) return State()
    if ((laterBuild == 0) != (laterUntil == 0L)) return State()
    return State(offer, confirmed, laterBuild, laterUntil, downloadId, lastResult)
}

data class NetworkRules(val metered: Boolean, val roaming: Boolean)
fun networkRules(mobile: Boolean) = NetworkRules(metered = mobile, roaming = false)

fun cleanFiles(folder: File?, name: String?): Boolean {
    if (folder == null) return false
    if (!folder.exists()) return true
    val files = folder.listFiles() ?: return false
    files.filter { it.name != name }.forEach { it.delete() }
    return folder.listFiles()?.all { it.name == name && it.isFile } ?: false
}
sealed class DownloadStatus {
    data object Nothing : DownloadStatus()
    data class Running(val bytes: Long, val total: Long) : DownloadStatus()
    data class Waiting(val reason: String) : DownloadStatus()
    data object Finished : DownloadStatus()
    data class Failed(val reason: String) : DownloadStatus()
}
data class Answer(val offer: Offer?, val later: Boolean, val download: DownloadStatus)
interface UpdateSystem {
    fun load(): State
    fun save(state: State)
    fun start(offer: Offer, mobile: Boolean, title: String): Long
    fun remove(id: Long)
    fun removeOrphans(savedId: Long)
    fun clean(name: String?): Boolean
    fun fileSize(name: String): Long?
    fun query(id: Long): DownloadStatus
}
class Updates(private val system: UpdateSystem, private val now: () -> Long, private val installed: () -> Int) {
    private var stateClean = true
    private fun state(): State {
        stateClean = true
        val s = system.load()
        system.removeOrphans(s.downloadId)
        if ((s.offer == null && (s.downloadId != 0L || s.confirmed != 0L || s.laterBuild != 0 || s.laterUntil != 0L)) ||
            (s.offer != null && (!s.offer.valid() || s.confirmed <= 0 || s.downloadId < 0))) {
            stateClean = clear(s); return State()
        }
        if (s.offer != null && installed() >= s.offer.build) { stateClean = clear(s); return State() }
        stateClean = system.clean(if (s.downloadId != 0L) s.offer?.name else null)
        return s
    }
    private fun clear(s: State): Boolean {
        if (s.downloadId != 0L) system.remove(s.downloadId)
        system.save(State())
        return system.clean(null)
    }
    fun read(): Answer {
        var s = state()
        var status = if (s.downloadId == 0L) DownloadStatus.Nothing else system.query(s.downloadId)
        if (status == DownloadStatus.Finished && (s.offer == null || system.fileSize(s.offer.name) != s.offer.size)) {
            system.remove(s.downloadId); system.clean(null)
            s = s.copy(downloadId = 0); system.save(s); status = DownloadStatus.Nothing
        }
        if (status == DownloadStatus.Nothing && s.downloadId != 0L) {
            system.clean(null); s = s.copy(downloadId = 0); system.save(s)
        }
        if (status is DownloadStatus.Failed && s.lastResult != status.reason) {
            s = s.copy(lastResult = status.reason); system.save(s)
        }
        val remaining = s.laterUntil - now()
        return Answer(s.offer, s.offer != null && s.laterBuild == s.offer.build && remaining in 1..(3 * DAY), status)
    }
    fun seen(offer: Offer) {
        require(offer.valid())
        var s = state()
        if (offer.build <= installed()) { clear(s); return }
        if (s.offer != null && offer.build < s.offer.build) return
        if (s.offer != null && s.offer != offer) { clear(s); s = State() }
        system.save(s.copy(offer = offer, confirmed = now()))
    }
    fun withdrawn() {
        val s = state()
        val cleaned = clear(s)
        check(stateClean && cleaned)
    }
    fun download(offer: Offer, mobile: Boolean, title: String): Boolean {
        require(offer.valid())
        val s = state()
        require(s.offer == offer)
        if (s.downloadId != 0L) {
            when (system.query(s.downloadId)) {
                is DownloadStatus.Running, is DownloadStatus.Waiting -> { check(stateClean); return true }
                DownloadStatus.Finished -> if (system.fileSize(offer.name) == offer.size) { check(stateClean); return true }
                else -> Unit
            }
            system.remove(s.downloadId)
        }
        system.save(s.copy(downloadId = 0))
        val cleaned = system.clean(null)
        check(stateClean && cleaned)
        val id = system.start(offer, mobile, title)
        system.save(s.copy(downloadId = id))
        return when (read().download) {
            is DownloadStatus.Running, is DownloadStatus.Waiting, DownloadStatus.Finished -> true
            else -> false
        }
    }
    fun cancel() {
        val s = state()
        if (s.downloadId != 0L) system.remove(s.downloadId)
        system.save(s.copy(downloadId = 0))
        val cleaned = system.clean(null)
        check(stateClean && cleaned)
    }
    fun later(build: Int) {
        val s = state()
        if (s.offer?.build == build) system.save(s.copy(laterBuild = build, laterUntil = now() + 3 * DAY))
    }
}
