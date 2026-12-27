package dev.relay.app.updates

import org.junit.Assert.*
import org.junit.Test
import java.nio.file.Files

class UpdatesTest {
    private val offer = Offer(7, "0.4.0", "relay-v0.4.0-android.apk", 10, "a".repeat(64))
    private class Fake : UpdateSystem {
        var values = stateValues(State())
        var saved: State
            get() = stateFromValues(values)
            set(value) { values = stateValues(value) }
        var status: DownloadStatus = DownloadStatus.Running(2, 10)
        var starts = 0
        var removes = 0
        var size: Long? = 10
        val ids = mutableSetOf<Long>()
        val files = mutableSetOf<String>()
        var failStart = false
        var failSaveWithDownload = false
        var failClean = false
        val mobileArguments = mutableListOf<Boolean>()
        override fun load() = saved
        override fun save(state: State) {
            check(!failSaveWithDownload || state.downloadId == 0L)
            saved = state
        }
        override fun start(offer: Offer, mobile: Boolean, title: String): Long {
            check(!failStart)
            mobileArguments.add(mobile)
            starts++; return starts.toLong().also { ids.add(it) }
        }
        override fun remove(id: Long) { removes++; ids.remove(id) }
        override fun removeOrphans(savedId: Long) { ids.removeAll { it != savedId } }
        override fun clean(name: String?): Boolean {
            if (failClean) return false
            files.removeAll { it != name }
            return true
        }
        override fun fileSize(name: String) = size
        override fun query(id: Long) = status
    }
    private val fake = Fake()
    private fun service(now: Long = 1_000_000_000, installed: Int = 1) = Updates(fake, { now }, { installed })

    @Test fun stateValuesRoundTripAndRejectMissingOrWrongTypes() {
        for (state in listOf(State(), State(offer, 123, 7, 456, 9, "no_room"))) {
            val values = stateValues(state)
            assertEquals(state, stateFromValues(values))
            for (key in values.keys) {
                assertEquals(State(), stateFromValues(values - key))
                assertEquals(State(), stateFromValues(values + (key to Any())))
            }
        }
        val values = stateValues(State(offer, 123))
        assertEquals(State(), stateFromValues(values + ("hasOffer" to false)))
    }
    @Test fun restartReadsOnlySavedValues() {
        service().seen(offer)
        service().download(offer, true, "Update")
        val restarted = Fake().apply { values = fake.values.toMap(); ids.addAll(fake.ids) }
        val answer = Updates(restarted, { 1_000_000_000 }, { 1 }).read()
        assertEquals(offer, answer.offer)
        assertEquals(DownloadStatus.Running(2, 10), answer.download)
        assertEquals(1L, restarted.saved.downloadId)
    }
    @Test fun networkRulesFollowAgreementAndNeverAllowRoaming() {
        assertEquals(NetworkRules(false, false), networkRules(false))
        assertEquals(NetworkRules(true, false), networkRules(true))
        service().seen(offer)
        service().download(offer, false, "Update")
        service().cancel()
        service().download(offer, true, "Update")
        assertEquals(listOf(false, true), fake.mobileArguments)
    }
    @Test fun cleanReportsMissingFolderAndUnlistablePath() {
        assertFalse(cleanFiles(null, null))
        val folder = Files.createTempDirectory("updates-clean").toFile()
        try {
            val keep = folder.resolve("keep").apply { writeText("kept") }
            folder.resolve("old").writeText("old")
            assertTrue(cleanFiles(folder, "keep"))
            assertTrue(keep.exists())
            assertFalse(cleanFiles(keep, null))
            assertTrue(cleanFiles(folder.resolve("missing"), null))
        } finally { folder.deleteRecursively() }
    }
    @Test fun cleanupFailureSavesStateAndReadAndSeenIgnoreIt() {
        service().seen(offer); service().download(offer, false, "Update")
        fake.files.add(offer.name); fake.failClean = true
        assertEquals(offer, service().read().offer)
        service().seen(offer)
        try { service().download(offer, false, "Update"); fail("active download must report cleanup failure") } catch (_: IllegalStateException) { }
        assertEquals(1L, fake.saved.downloadId)
        try { service().cancel(); fail("cancel must report cleanup failure") } catch (_: IllegalStateException) { }
        assertEquals(0L, fake.saved.downloadId)
        assertEquals(offer, fake.saved.offer)
        try { service().download(offer, false, "Update"); fail("download must report cleanup failure") } catch (_: IllegalStateException) { }
        assertEquals(0L, fake.saved.downloadId)
        assertEquals(1, fake.starts)
        try { service().withdrawn(); fail("withdrawal must report cleanup failure") } catch (_: IllegalStateException) { }
        assertEquals(State(), fake.saved)
        fake.failClean = false
        service().read()
        assertTrue(fake.files.isEmpty())
    }
    @Test fun cancelRemovesDownloadAndFileButKeepsOffer() {
        service().seen(offer); service().download(offer, false, "Update")
        fake.files.add(offer.name)
        service().cancel()
        assertTrue(fake.ids.isEmpty())
        assertTrue(fake.files.isEmpty())
        assertEquals(offer, service().read().offer)
        assertTrue(service().download(offer, true, "Update"))
        assertEquals(2, fake.starts)
    }

    @Test fun validatesNamesAndOffers() {
        assertTrue(offer.valid())
        assertFalse(offer.copy(name = "../x").valid())
        assertFalse(offer.copy(name = "relay-v0.4.0-android/x.apk").valid())
        assertFalse(offer.copy(version = "0.4..0").valid())
        assertFalse(offer.copy(size = 0).valid())
    }
    @Test fun downloadSurvivesRestartAndDoubleTap() {
        service().seen(offer)
        service().download(offer, false, "Update")
        service().download(offer, false, "Update")
        assertEquals(1, fake.starts)
        assertTrue(service().read().download is DownloadStatus.Running)
        fake.status = DownloadStatus.Waiting("wifi")
        assertEquals(DownloadStatus.Waiting("wifi"), service().read().download)
        fake.status = DownloadStatus.Failed("no_room")
        assertEquals(DownloadStatus.Failed("no_room"), service().read().download)
        fake.status = DownloadStatus.Failed("not_found")
        assertEquals(DownloadStatus.Failed("not_found"), service().read().download)
        fake.status = DownloadStatus.Failed("refused")
        assertEquals(DownloadStatus.Failed("refused"), service().read().download)
        fake.status = DownloadStatus.Waiting("connection")
        assertEquals(DownloadStatus.Waiting("connection"), service().read().download)
        fake.status = DownloadStatus.Waiting("retry")
        assertEquals(DownloadStatus.Waiting("retry"), service().read().download)
        fake.status = DownloadStatus.Nothing
        assertEquals(DownloadStatus.Nothing, service().read().download)
    }
    @Test fun missingFinishedFileCanDownloadAgain() {
        service().seen(offer); service().download(offer, false, "Update")
        fake.status = DownloadStatus.Finished
        assertEquals(DownloadStatus.Finished, service().read().download)
        fake.size = null
        assertEquals(DownloadStatus.Nothing, service().read().download)
        service().download(offer, false, "Update")
        assertEquals(2, fake.starts)
    }
    @Test fun replacementWithdrawalAndManualUpdateClearDownloads() {
        service().seen(offer); service().download(offer, false, "Update")
        fake.files.add(offer.name)
        val newer = offer.copy(build = 8)
        service().seen(newer)
        assertEquals(1, fake.removes)
        assertTrue(fake.files.isEmpty())
        service().download(newer, false, "Update")
        fake.files.add(newer.name)
        service().withdrawn()
        assertEquals(2, fake.removes)
        assertTrue(fake.files.isEmpty())
        service().seen(offer); service().download(offer, false, "Update")
        fake.files.add(offer.name)
        assertNull(service(installed = 7).read().offer)
        assertEquals(3, fake.removes)
        assertTrue(fake.files.isEmpty())
    }
    @Test fun laterExpiresAndClockChangesCannotHideForever() {
        val now = 1_000_000_000L
        service(now).seen(offer); service(now).later(7)
        assertTrue(service(now).read().later)
        assertFalse(service(now - 1).read().later)
        assertFalse(service(now + 3 * DAY).read().later)
        service(now).seen(offer.copy(build = 8))
        assertFalse(service(now).read().later)
    }
    @Test fun brokenStateIsEmpty() {
        fake.saved = State(offer = offer.copy(name = "../bad"), downloadId = 4)
        assertNull(service().read().offer)
    }
    @Test fun orphanedDownloadsAreRemovedOnEveryStateRead() {
        fake.ids.add(42)
        service().read()
        assertTrue(fake.ids.isEmpty())
        service().seen(offer); service().download(offer, false, "Update")
        fake.ids.add(43)
        service().read()
        assertEquals(setOf(1L), fake.ids)
        fake.saved = State(offer = offer.copy(name = "../bad"), downloadId = 1)
        fake.ids.add(44)
        service().read()
        assertTrue(fake.ids.isEmpty())
    }
    @Test fun downloadReportsActiveAndStartErrors() {
        service().seen(offer)
        assertTrue(service().download(offer, false, "Update"))
        assertTrue(service().download(offer, false, "Update"))
        fake.status = DownloadStatus.Waiting("wifi")
        assertTrue(service().download(offer, false, "Update"))
        fake.status = DownloadStatus.Finished
        assertTrue(service().download(offer, false, "Update"))
        fake.status = DownloadStatus.Failed("no_room")
        fake.failStart = true
        try {
            service().download(offer, false, "Update")
            fail("start failure must reach the caller")
        } catch (_: IllegalStateException) { }
    }
    @Test fun fileGoneDaysAfterRestartCanBeDownloadedAgain() {
        val now = 1_000_000_000L
        service(now).seen(offer); service(now).download(offer, false, "Update")
        fake.status = DownloadStatus.Finished
        fake.size = null
        assertEquals(DownloadStatus.Nothing, service(now + 5 * DAY).read().download)
        fake.status = DownloadStatus.Running(0, 10)
        assertTrue(service(now + 5 * DAY).download(offer, false, "Update"))
        assertEquals(2, fake.starts)
    }
    @Test fun immediatelyFailedStartReturnsFalse() {
        service().seen(offer)
        fake.status = DownloadStatus.Failed("not_found")
        assertFalse(service().download(offer, false, "Update"))
    }
    @Test fun interruptedSaveRemovesUntrackedDownloadOnRestart() {
        service().seen(offer)
        fake.failSaveWithDownload = true
        try {
            service().download(offer, false, "Update")
            fail("save failure must reach the caller")
        } catch (_: IllegalStateException) { }
        assertEquals(setOf(1L), fake.ids)
        fake.failSaveWithDownload = false
        assertEquals(DownloadStatus.Nothing, service().read().download)
        assertTrue(fake.ids.isEmpty())
    }
    @Test fun wrongSizeAndUserRemovalAllowAnotherDownload() {
        service().seen(offer); service().download(offer, false, "Update")
        fake.status = DownloadStatus.Finished
        fake.size = 9
        assertEquals(DownloadStatus.Nothing, service().read().download)
        fake.status = DownloadStatus.Running(0, 10)
        assertTrue(service().download(offer, false, "Update"))
        fake.status = DownloadStatus.Nothing
        assertEquals(DownloadStatus.Nothing, service().read().download)
        assertEquals(0L, fake.saved.downloadId)
    }
}
