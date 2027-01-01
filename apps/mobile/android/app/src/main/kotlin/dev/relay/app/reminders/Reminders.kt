package dev.relay.app.reminders

private val idPattern = Regex("[23456789abcdefghjkmnpqrstuvwxyz]{10}")
fun validId(id: String): Boolean = idPattern.matches(id)

// The ID is part of the intent's action. Android compares actions when it looks for an existing
// PendingIntent, so every reminder has its own one without a number that could collide.
const val ALERT = "dev.relay.app.reminders.ALERT:"
const val OPEN = "dev.relay.app.reminders.OPEN:"
fun idFromAction(prefix: String, action: String?): String? =
    action?.takeIf { it.startsWith(prefix) }?.removePrefix(prefix)?.takeIf(::validId)

class Item(val id: String, val at: Long, val text: String) {
    fun valid(): Boolean = validId(id) && at > 0 && text.isNotBlank()
    // The text is private: it must not reach a log through an error message (SEC-001).
    override fun toString() = "Item($id)"
}

/** Reads the private file: ID to time. Anything unexpected in it makes it empty. */
fun timesFromValues(values: Map<String, *>): Map<String, Long> {
    val times = mutableMapOf<String, Long>()
    for ((id, at) in values) {
        if (!validId(id) || at !is Long || at <= 0) return emptyMap()
        times[id] = at
    }
    return times
}

interface ReminderSystem {
    fun load(): Map<String, Long>
    fun save(times: Map<String, Long>)
    fun loadAlerts(): Pair<String?, Map<String, Long>>
    fun saveAlerts(account: String?, times: Map<String, Long>)
    /** Sets the alarm of this reminder, instead of an earlier one. */
    fun schedule(item: Item)
    /** Sets an alarm again when only its time is known. */
    fun restore(id: String, at: Long)
    fun cancel(id: String)
    /** Shows the alert; without a text it is a general one. */
    fun show(id: String, at: Long, text: String?)
    fun shown(): Set<String>
    fun dismiss(id: String)
}

/** The rules for the alarms. Not safe for several threads: callers use one executor. */
class Reminders(private val system: ReminderSystem, private val now: () -> Long) {
    private var lastAccount: String? = null

    /**
     * Makes the alarms match [items], all open reminders. A due one gets no new alarm, but one
     * that is only late still comes. Alerts of reminders that are done, gone or moved leave the
     * screen.
     */
    fun sync(account: String, items: List<Item>) {
        require(account.isNotEmpty() && items.all { it.valid() } && items.distinctBy { it.id }.size == items.size)
        val time = now()
        val old = system.load()
        val (alertAccount, storedAlerts) = system.loadAlerts()
        val otherAccount = (lastAccount != null && lastAccount != account) ||
            (alertAccount != null && alertAccount != account)
        val alerts = if (alertAccount == account && !otherAccount) storedAlerts else emptyMap()
        val remembered = items.filter { alerts[it.id] == it.at }
        val (coming, due) = items.partition { it.at > time && alerts[it.id] != it.at }
        val kept = coming + due.filter { old[it.id] == it.at && alerts[it.id] != it.at }
        // Saved first: an alarm the file does not know shows nothing, even if cancelling it fails.
        system.save(kept.associate { it.id to it.at })
        (old.keys - kept.map { it.id }.toSet()).forEach(system::cancel)
        val dueIds = due.map { it.id }.toSet()
        val rememberedIds = remembered.map { it.id }.toSet()
        system.shown().filter { otherAccount || it !in dueIds || (it in alerts && it !in rememberedIds) }
            .forEach(system::dismiss)
        coming.forEach(system::schedule)
        system.saveAlerts(account, remembered.associate { it.id to it.at })
        lastAccount = account
    }

    /** After sign-out: no alarm and no alert is left. One that can't be removed doesn't keep the others. */
    fun clear() {
        val old = system.load()
        lastAccount = null
        val results = listOf(runCatching { system.save(emptyMap()) }) +
            runCatching { system.saveAlerts(null, emptyMap()) } +
            old.keys.map { runCatching { system.cancel(it) } } +
            runCatching { system.shown() }.let { shown ->
                shown.getOrDefault(emptySet()).map { runCatching { system.dismiss(it) } } + shown
            }
        results.forEach { it.getOrThrow() }
    }

    /** After a restart or an app update. A time that passed meanwhile alerts at once. */
    fun restart() = system.load().forEach { (id, at) -> system.restore(id, at) }

    /** An alarm went off. One that was cancelled or moved in the meantime shows nothing. */
    fun fired(id: String, at: Long, text: String?) {
        val times = system.load()
        if (times[id] != at) return
        // Shown first: after a crash in between, twice is better than never.
        system.show(id, at, text)
        val (account, alerts) = system.loadAlerts()
        try {
            system.saveAlerts(account, alerts + (id to at))
        } catch (_: Exception) {
            // A failed marker write must not prevent removing the alarm time.
        }
        system.save(times - id)
        // Android keeps the text with an alarm that went off until somebody cancels it.
        system.cancel(id)
    }
}

/** The reminder whose alert was tapped, handed out once. */
class Opened {
    private var id: String? = null
    /** Returns whether this was a tap. A start from the recent apps repeats an old intent. */
    fun arrived(action: String?, repeated: Boolean): Boolean {
        val tapped = idFromAction(OPEN, action)
        if (tapped == null || repeated) return false
        id = tapped
        return true
    }
    fun take(): String? = id.also { id = null }
}

/**
 * [on]: Android shows our alerts. [asks]: Android 13 and later, where the user is asked.
 * [held]: the permission is given. [canExplain]: refused once, asking again is possible.
 * [refused]: [canExplain] was true before, so when it no longer is, the refusal is final.
 */
fun permissionState(on: Boolean, asks: Boolean, held: Boolean, canExplain: Boolean, refused: Boolean): String = when {
    on -> "granted"
    !asks || held -> "blocked"
    canExplain -> "denied"
    refused -> "blocked"
    else -> "ask"
}
