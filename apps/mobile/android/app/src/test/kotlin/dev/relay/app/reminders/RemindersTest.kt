package dev.relay.app.reminders

import org.junit.Assert.*
import org.junit.Test

class RemindersTest {
    private val a = "abcdefghjk"
    private val b = "bcdefghjkm"
    private val c = "cdefghjkmn"
    private var now = 1_000L
    private class Crash : Error()

    /** What Android does: an alarm keeps its time and the text it was set with. */
    private class Fake : ReminderSystem {
        var values: Map<String, Any> = emptyMap()
        var alertValues: Map<String, Any> = emptyMap()
        var alertAccount: String? = null
        val alarms = mutableMapOf<String, Pair<Long, String?>>()
        val alerts = mutableMapOf<String, String?>()
        val texts = mutableSetOf<String>()
        var failSave = false
        var failAlertSave = false
        var failCancel = false
        var failFor: String? = null
        var crashAfter: String? = null
        var shows = 0
        override fun load() = timesFromValues(values)
        override fun save(times: Map<String, Long>) { check(!failSave); values = times; check(crashAfter != "save") }
        override fun loadAlerts() = alertAccount to if (alertAccount == null) emptyMap() else timesFromValues(alertValues)
        override fun saveAlerts(account: String?, times: Map<String, Long>) {
            check(!failAlertSave)
            alertAccount = account
            alertValues = times
            if (crashAfter == "marker") throw Crash()
        }
        override fun schedule(item: Item) { alarms[item.id] = item.at to item.text; texts += item.id }
        override fun restore(id: String, at: Long) { alarms[id] = at to alarms[id]?.second }
        override fun cancel(id: String) { check(!failCancel && id != failFor); alarms.remove(id); texts -= id }
        override fun show(id: String, at: Long, text: String?) { alerts[id] = text; shows++; check(crashAfter != "show") }
        override fun shown() = alerts.keys.toSet()
        override fun dismiss(id: String) { if (crashAfter == "dismiss") throw Crash(); check(id != failFor); alerts.remove(id) }
    }
    private val fake = Fake()
    private val reminders = Reminders(fake) { now }
    private fun fire(id: String) {
        val (at, text) = fake.alarms.remove(id)!!
        Reminders(fake) { now }.fired(id, at, text)
    }
    private fun fails(action: () -> Unit) {
        try { action() } catch (_: Exception) { return } catch (_: Crash) { return }
        fail("must fail")
    }

    @Test fun syncReplacesTheWholeSet() {
        reminders.sync("u", listOf(Item(a, 2_000, "one"), Item(b, 3_000, "two")))
        reminders.sync("u", listOf(Item(b, 4_000, "new"), Item(c, 5_000, "three")))
        assertEquals(mapOf(b to (4_000L to "new"), c to (5_000L to "three")), fake.alarms)
        assertEquals(mapOf(b to 4_000L, c to 5_000L), fake.values)
        reminders.sync("u", emptyList())
        assertTrue(fake.alarms.isEmpty())
        assertTrue(fake.values.isEmpty())
    }
    @Test fun dueRemindersGetNoNewAlarmButALateOneStillComes() {
        reminders.sync("u", listOf(Item(a, 2_000, "one")))
        now = 2_000
        reminders.sync("u", listOf(Item(a, 2_000, "one"), Item(b, 1_999, "two"), Item(c, 2_001, "three")))
        assertEquals(setOf(a, c), fake.alarms.keys)
        assertEquals(mapOf(a to 2_000L, c to 2_001L), fake.values)
        fire(a)
        assertEquals(mapOf<String, String?>(a to "one"), fake.alerts)
        // Alerted once: the next sync sets nothing for it.
        reminders.sync("u", listOf(Item(a, 2_000, "one"), Item(c, 2_001, "three")))
        assertEquals(setOf(c), fake.alarms.keys)
        assertEquals(setOf(a), fake.alerts.keys)
    }
    @Test fun aLateAlarmOfADoneReminderNeverComes() {
        reminders.sync("u", listOf(Item(a, 2_000, "one")))
        now = 2_000
        reminders.sync("u", emptyList())
        assertTrue(fake.alarms.isEmpty())
        assertTrue(fake.values.isEmpty())
    }
    @Test fun wrongSyncChangesNothing() {
        reminders.sync("u", listOf(Item(a, 2_000, "one")))
        val bad = listOf(
            listOf(Item("short", 2_000, "x")), listOf(Item(b, 0, "x")), listOf(Item(b, 2_000, " ")),
            listOf(Item(b, 2_000, "x"), Item(b, 3_000, "y")),
        )
        bad.forEach { fails { reminders.sync("u", it) } }
        fails { reminders.sync("", emptyList()) }
        fake.failSave = true
        fails { reminders.sync("u", emptyList()) }
        assertEquals(mapOf(a to (2_000L to "one")), fake.alarms)
        assertEquals(mapOf(a to 2_000L), fake.values)
    }
    @Test fun anAlarmShowsItsTextOnce() {
        reminders.sync("u", listOf(Item(a, 2_000, "one"), Item(b, 3_000, "two")))
        now = 2_000
        fire(a)
        assertEquals(mapOf<String, String?>(a to "one"), fake.alerts)
        assertEquals(mapOf(b to 3_000L), fake.values)
        fake.alerts.clear()
        reminders.fired(a, 2_000, "one")
        assertTrue(fake.alerts.isEmpty())
    }
    @Test fun clockBackKeepsTheAlertAndNeverSchedulesItAgain() {
        val item = Item(a, 2_000, "one")
        reminders.sync("u", listOf(item))
        now = 2_000
        fire(a)
        assertEquals(mapOf(a to 2_000L), fake.alertValues)
        now = 1_000
        Reminders(fake) { now }.sync("u", listOf(item))
        assertEquals(setOf(a), fake.alerts.keys)
        assertTrue(fake.alarms.isEmpty())
        assertTrue(fake.values.isEmpty())
        now = 2_000
        reminders.sync("u", listOf(item))
        assertEquals(setOf(a), fake.alerts.keys)
        assertTrue(fake.alarms.isEmpty())
        assertEquals(1, fake.shows)
    }
    @Test fun movingAnAlertedReminderForgetsItsOldTime() {
        reminders.sync("u", listOf(Item(a, 2_000, "one")))
        now = 2_000
        fire(a)
        now = 1_000
        reminders.sync("u", listOf(Item(a, 3_000, "moved")))
        assertTrue(fake.alertValues.isEmpty())
        assertTrue(fake.alerts.isEmpty())
        assertEquals(3_000L to "moved", fake.alarms[a])
        now = 3_000
        fire(a)
        assertEquals(2, fake.shows)
        assertEquals(mapOf(a to 3_000L), fake.alertValues)
    }
    @Test fun movingAnAlertedReminderToAnAlreadyDueTimeDismissesTheOldAlert() {
        reminders.sync("u", listOf(Item(a, 2_000, "one")))
        now = 2_000
        fire(a)
        reminders.sync("u", listOf(Item(a, 1_500, "moved")))
        assertTrue(fake.alertValues.isEmpty())
        assertTrue(fake.alerts.isEmpty())
        assertTrue(fake.alarms.isEmpty())
    }
    @Test fun doneThenReusedIdAndTimeCanAlertAgain() {
        val item = Item(a, 2_000, "one")
        reminders.sync("u", listOf(item))
        now = 2_000
        fire(a)
        reminders.sync("u", emptyList())
        assertTrue(fake.alertValues.isEmpty())
        assertTrue(fake.alerts.isEmpty())
        now = 1_000
        reminders.sync("u", listOf(item))
        assertEquals(2_000L to "one", fake.alarms[a])
        now = 2_000
        fire(a)
        assertEquals(2, fake.shows)
    }
    @Test fun accountChangeForgetsMarkersEvenForTheSameIdAndTime() {
        val item = Item(a, 2_000, "one")
        reminders.sync("u", listOf(item))
        now = 2_000
        fire(a)
        now = 1_000
        reminders.sync("other", listOf(item))
        assertTrue(fake.alertValues.isEmpty())
        assertTrue(fake.alerts.isEmpty())
        assertEquals(2_000L to "one", fake.alarms[a])
    }
    @Test fun accountChangeAfterRestartDoesNotTrustThePreviousAccountsMarker() {
        val item = Item(a, 2_000, "one")
        reminders.sync("u", listOf(item))
        now = 2_000
        fire(a)
        now = 1_000
        Reminders(fake) { now }.sync("other", listOf(item))
        assertEquals("other", fake.alertAccount)
        assertTrue(fake.alertValues.isEmpty())
        assertTrue(fake.alerts.isEmpty())
        assertEquals(2_000L to "one", fake.alarms[a])
    }
    @Test fun markersWithoutAnAccountAreIgnored() {
        fake.alertValues = mapOf(a to 2_000L)
        reminders.sync("u", listOf(Item(a, 2_000, "one")))
        assertEquals(2_000L to "one", fake.alarms[a])
        assertEquals("u", fake.alertAccount)
        assertTrue(fake.alertValues.isEmpty())
    }
    @Test fun syncRetriesDismissalAfterCrashBeforeSavingMarkers() {
        reminders.sync("u", listOf(Item(a, 2_000, "one")))
        now = 2_000
        fire(a)
        fake.crashAfter = "dismiss"
        fails { reminders.sync("u", listOf(Item(a, 1_500, "moved"))) }
        assertEquals(mapOf(a to 2_000L), fake.alertValues)
        assertEquals(setOf(a), fake.alerts.keys)
        fake.crashAfter = null
        Reminders(fake) { now }.sync("u", listOf(Item(a, 1_500, "moved")))
        assertTrue(fake.alerts.isEmpty())
        assertTrue(fake.alertValues.isEmpty())
    }
    @Test fun failedMarkerSaveWhenFiredStillRemovesTheAlarmTime() {
        reminders.sync("u", listOf(Item(a, 2_000, "one")))
        fake.failAlertSave = true
        fire(a)
        assertEquals(setOf(a), fake.alerts.keys)
        assertTrue(fake.values.isEmpty())
        assertTrue(fake.alarms.isEmpty())
        Reminders(fake) { now }.restart()
        assertTrue(fake.alarms.isEmpty())
    }
    @Test fun failedMarkerSaveInSyncReportsFailureAfterSettingAlarms() {
        reminders.sync("u", listOf(Item(a, 2_000, "one")))
        now = 2_000
        fire(a)
        fake.failAlertSave = true
        now = 1_000
        fails { reminders.sync("u", listOf(Item(a, 3_000, "moved"))) }
        assertTrue(fake.alerts.isEmpty())
        assertEquals(3_000L to "moved", fake.alarms[a])
        assertEquals(mapOf(a to 2_000L), fake.alertValues)
        fake.failAlertSave = false
        Reminders(fake) { now }.sync("u", listOf(Item(a, 3_000, "moved")))
        assertTrue(fake.alertValues.isEmpty())
    }
    @Test fun failedMarkerSaveInClearReportsFailureAfterOtherCleanup() {
        reminders.sync("u", listOf(Item(a, 2_000, "one"), Item(b, 3_000, "two")))
        now = 2_000
        fire(a)
        fake.failAlertSave = true
        fails { reminders.clear() }
        assertTrue(fake.values.isEmpty())
        assertTrue(fake.alarms.isEmpty())
        assertTrue(fake.alerts.isEmpty())
        assertEquals(mapOf(a to 2_000L), fake.alertValues)
        fake.failAlertSave = false
        Reminders(fake) { now }.clear()
        assertTrue(fake.alertValues.isEmpty())
        assertNull(fake.alertAccount)
    }
    @Test fun clearForgetsMarkersForAReusedIdAndTime() {
        val item = Item(a, 2_000, "one")
        reminders.sync("u", listOf(item))
        now = 2_000
        fire(a)
        reminders.clear()
        assertTrue(fake.alertValues.isEmpty())
        now = 1_000
        reminders.sync("u", listOf(item))
        assertEquals(2_000L to "one", fake.alarms[a])
    }
    @Test fun crashAfterEachFiredStepNeverLosesTheAlert() {
        for (step in listOf("show", "marker", "save")) {
            val system = Fake()
            val item = Item(a, 2_000, "one")
            val service = Reminders(system) { now }
            now = 1_000
            service.sync("u", listOf(item))
            now = 2_000
            system.crashAfter = step
            fails { service.fired(a, item.at, item.text) }
            assertEquals(1, system.shows)
            system.crashAfter = null
            system.alarms.clear()
            Reminders(system) { now }.restart()
            if (step != "save") {
                assertEquals(2_000L to null, system.alarms[a])
                Reminders(system) { now }.fired(a, item.at, null)
                assertEquals(2, system.shows)
            } else {
                assertTrue(system.alarms.isEmpty())
            }
            now = 1_000
            service.sync("u", listOf(item))
            assertTrue(system.alarms.isEmpty())
            assertEquals(setOf(a), system.alerts.keys)
        }
    }
    @Test fun syncAfterCrashWithMarkerAndAlarmDoesNotRepeat() {
        val item = Item(a, 2_000, "one")
        reminders.sync("u", listOf(item))
        now = 2_000
        fake.crashAfter = "marker"
        fails { reminders.fired(a, item.at, item.text) }
        fake.crashAfter = null
        now = 1_000
        Reminders(fake) { now }.sync("u", listOf(item))
        assertTrue(fake.alarms.isEmpty())
        assertTrue(fake.values.isEmpty())
        assertEquals(setOf(a), fake.alerts.keys)
        assertEquals(1, fake.shows)
    }
    @Test fun restartWithMarkersStillRestoresOnlySavedAlarms() {
        reminders.sync("u", listOf(Item(a, 2_000, "one"), Item(b, 3_000, "two")))
        now = 2_000
        fire(a)
        fake.alarms.clear()
        Reminders(fake) { now }.restart()
        assertEquals(mapOf(b to (3_000L to null)), fake.alarms)
        assertEquals(mapOf(a to 2_000L), fake.alertValues)
    }
    @Test fun damagedMarkersActLikeNoMarkers() {
        val item = Item(a, 2_000, "one")
        fake.alertAccount = "u"
        fake.alertValues = mapOf(a to "bad")
        reminders.sync("u", listOf(item))
        assertEquals(2_000L to "one", fake.alarms[a])
        now = 2_000
        fire(a)
        assertEquals(mapOf(a to 2_000L), fake.alertValues)
        assertEquals(1, fake.shows)
    }
    @Test fun aLateAlarmAfterSignOutOrMoveShowsNothing() {
        reminders.sync("u", listOf(Item(a, 2_000, "one"), Item(b, 2_000, "two")))
        reminders.sync("u", listOf(Item(a, 9_000, "one"), Item(b, 2_000, "two")))
        reminders.fired(a, 2_000, "one")
        assertTrue(fake.alerts.isEmpty())
        assertEquals(9_000L, fake.values[a])
        reminders.clear()
        reminders.fired(b, 2_000, "two")
        assertTrue(fake.alerts.isEmpty())
    }
    @Test fun clearRemovesAlarmsAlertsAndTimes() {
        reminders.sync("u", listOf(Item(a, 2_000, "one"), Item(b, 3_000, "two")))
        fire(a)
        reminders.clear()
        assertTrue(fake.alarms.isEmpty())
        assertTrue(fake.alerts.isEmpty())
        assertTrue(fake.values.isEmpty())
    }
    @Test fun clearIsSafeWhenOneHalfFails() {
        reminders.sync("u", listOf(Item(a, 2_000, "one")))
        fake.failSave = true
        fails { reminders.clear() }
        assertTrue(fake.alarms.isEmpty())
        fake.failSave = false
        reminders.sync("u", listOf(Item(a, 2_000, "one")))
        fake.failCancel = true
        fails { reminders.clear() }
        fire(a)
        assertTrue(fake.alerts.isEmpty())
    }
    @Test fun androidForgetsTheTextOfAnAlarmThatWentOff() {
        reminders.sync("u", listOf(Item(a, 2_000, "one"), Item(b, 3_000, "two")))
        fire(a)
        assertEquals(setOf(b), fake.texts)
        assertEquals(setOf(b), fake.alarms.keys)
    }
    @Test fun clearRemovesTheOthersWhenOneFails() {
        val items = listOf(Item(a, 2_000, "one"), Item(b, 2_000, "two"), Item(c, 9_000, "three"))
        reminders.sync("u", items)
        now = 2_000
        fire(a); fire(b)
        fake.alarms[a] = 2_000L to "one"
        fake.values = fake.values + (a to 2_000L)
        fake.failFor = a
        fails { reminders.clear() }
        assertEquals(setOf(a), fake.alerts.keys)
        assertEquals(setOf(a), fake.alarms.keys)
        assertTrue(fake.values.isEmpty())
    }
    @Test fun syncKeepsOnlyAlertsOfRemindersThatAreStillDue() {
        reminders.sync("u", listOf(Item(a, 2_000, "one"), Item(b, 2_000, "two")))
        now = 2_000
        fire(a); fire(b)
        reminders.sync("u", listOf(Item(a, 2_000, "one"), Item(b, 9_000, "two")))
        assertEquals(setOf(a), fake.alerts.keys)
        reminders.sync("u", listOf(Item(b, 9_000, "two")))
        assertTrue(fake.alerts.isEmpty())
        now = 9_000
        fire(b)
        reminders.sync("other", listOf(Item(b, 9_000, "two")))
        assertTrue(fake.alerts.isEmpty())
    }
    @Test fun restartSetsAlarmsWithoutTextAndMissedOnesToo() {
        reminders.sync("u", listOf(Item(a, 2_000, "one"), Item(b, 9_000, "two")))
        fake.alarms.clear()
        now = 5_000
        Reminders(fake) { now }.restart()
        assertEquals(mapOf(a to (2_000L to null), b to (9_000L to null)), fake.alarms)
        fire(a)
        assertEquals(mapOf<String, String?>(a to null), fake.alerts)
        reminders.sync("u", listOf(Item(b, 9_000, "two")))
        assertEquals(9_000L to "two", fake.alarms[b])
        reminders.clear()
        reminders.restart()
        assertTrue(fake.alarms.isEmpty())
    }
    @Test fun damagedFileIsEmpty() {
        val good = mapOf(a to 2_000L)
        assertEquals(good, timesFromValues(good))
        for (bad in listOf<Map<String, Any?>>(mapOf(b to 2), mapOf(b to "2000"), mapOf(b to -1L), mapOf("x" to 2_000L), mapOf(b to null))) {
            assertTrue(timesFromValues(good + bad).isEmpty())
        }
        fake.values = good + ("x" to "y")
        reminders.fired(a, 2_000, "one")
        reminders.restart()
        assertTrue(fake.alerts.isEmpty())
        assertTrue(fake.alarms.isEmpty())
        reminders.sync("u", listOf(Item(b, 3_000, "two")))
        assertEquals(mapOf(b to 3_000L), fake.values)
    }
    @Test fun theFileAndMessagesNeverHoldTheText() {
        reminders.sync("u", listOf(Item(a, 2_000, "secret")))
        assertFalse(fake.values.toString().contains("secret"))
        fire(a)
        assertEquals(mapOf(a to 2_000L), fake.alertValues)
        assertFalse(fake.alertValues.toString().contains("secret"))
        assertFalse(listOf(Item(a, 2_000, "secret")).toString().contains("secret"))
    }
    @Test fun actionsCarryTheIdAndRejectOthers() {
        assertEquals(a, idFromAction(ALERT, ALERT + a))
        assertNull(idFromAction(OPEN, ALERT + a))
        assertNull(idFromAction(OPEN, null))
        assertNull(idFromAction(OPEN, "android.intent.action.MAIN"))
        assertNull(idFromAction(OPEN, OPEN + "../../etc"))
        for (id in listOf("", "abcdefghj", "abcdefghjkm", "abcdefghj1", "Abcdefghjk", "abcdefghj\n", "abcdefghjk\n")) assertFalse(validId(id))
    }
    @Test fun aTapIsHandedOutOnce() {
        val opened = Opened()
        assertNull(opened.take())
        assertTrue(opened.arrived(OPEN + a, repeated = false))
        assertFalse(opened.arrived("android.intent.action.MAIN", repeated = false))
        assertEquals(a, opened.take())
        assertNull(opened.take())
        assertFalse(opened.arrived(OPEN + a, repeated = true))
        assertNull(opened.take())
        opened.arrived(OPEN + a, repeated = false)
        opened.arrived(OPEN + b, repeated = false)
        assertEquals(b, opened.take())
    }
    @Test fun permissionStates() {
        fun state(on: Boolean = false, asks: Boolean = true, held: Boolean = false, canExplain: Boolean = false, refused: Boolean = false) =
            permissionState(on, asks, held, canExplain, refused)
        assertEquals("ask", state())
        assertEquals("denied", state(canExplain = true))
        assertEquals("denied", state(canExplain = true, refused = true))
        assertEquals("blocked", state(refused = true))
        assertEquals("granted", state(on = true, held = true))
        assertEquals("blocked", state(held = true))
        assertEquals("granted", state(on = true, asks = false, held = true))
        assertEquals("blocked", state(asks = false, held = true))
    }
}
