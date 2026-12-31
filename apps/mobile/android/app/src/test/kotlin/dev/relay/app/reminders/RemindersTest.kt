package dev.relay.app.reminders

import org.junit.Assert.*
import org.junit.Test

class RemindersTest {
    private val a = "abcdefghjk"
    private val b = "bcdefghjkm"
    private val c = "cdefghjkmn"
    private var now = 1_000L

    /** What Android does: an alarm keeps its time and the text it was set with. */
    private class Fake : ReminderSystem {
        var values: Map<String, Any> = emptyMap()
        val alarms = mutableMapOf<String, Pair<Long, String?>>()
        val alerts = mutableMapOf<String, String?>()
        val texts = mutableSetOf<String>()
        var failSave = false
        var failCancel = false
        var failFor: String? = null
        override fun load() = timesFromValues(values)
        override fun save(times: Map<String, Long>) { check(!failSave); values = times }
        override fun schedule(item: Item) { alarms[item.id] = item.at to item.text; texts += item.id }
        override fun restore(id: String, at: Long) { alarms[id] = at to alarms[id]?.second }
        override fun cancel(id: String) { check(!failCancel && id != failFor); alarms.remove(id); texts -= id }
        override fun show(id: String, at: Long, text: String?) { alerts[id] = text }
        override fun shown() = alerts.keys.toSet()
        override fun dismiss(id: String) { check(id != failFor); alerts.remove(id) }
    }
    private val fake = Fake()
    private val reminders = Reminders(fake) { now }
    private fun fire(id: String) {
        val (at, text) = fake.alarms.remove(id)!!
        Reminders(fake) { now }.fired(id, at, text)
    }
    private fun fails(action: () -> Unit) {
        try { action() } catch (_: Exception) { return }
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
