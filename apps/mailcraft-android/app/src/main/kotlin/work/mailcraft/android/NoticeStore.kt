// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
package work.mailcraft.android

import java.io.File
import java.io.IOException
import java.util.UUID
import uniffi.mailcraft_mobile.CoreException

/** A swipe not yet told to the core: of one [message], or (no message) of the summary, which stood for [state]. */
internal data class Sweep(val account: ULong, val message: ULong?, val state: String)

/** Tells one state of a group from another in a summary's swipe, naming no message. */
internal fun stateMark(state: String): Int = state.hashCode()

/**
 * What the app keeps of the new-mail groups between runs, in files of its own in the app's private
 * no-backup folder (so never in a notification, where a message's number would show, and never in a
 * backup): for each account the group's state as the core gave it (digits, points and commas: numbers
 * only, no text of a message), and the swipes the core has not heard of yet. Written before the
 * notification is shown and before a receiver finishes, so that a process that ends loses nothing.
 * Bounded; a missing or damaged file is nothing, never a crash.
 */
internal class NoticeStore(private val dir: File) {
    private val groups = File(dir, "groups")
    private val sweeps = File(dir, "sweeps")

    /** Accounts whose kept state has been read and not yet given back: it is not written over. */
    private val unrestored = mutableSetOf<ULong>()

    /** The groups kept, at most [MOST_GROUPS]; they are not written over until [restored]. */
    @Synchronized
    fun load(): List<Pair<ULong, String>> {
        val files = groups.listFiles().orEmpty().sortedBy { it.name }.take(MOST_GROUPS)
        val kept = files.mapNotNull { file ->
            val account = file.name.toULongOrNull()
            val state = account?.let { read(file) }?.takeIf { it.isNotEmpty() && plain(it) }
            if (account == null || state == null) {
                file.delete()
                null
            } else {
                account to state
            }
        }
        unrestored += kept.map { it.first }
        return kept
    }

    /** [account]'s group was given back to the core (or there is none to give back): it may be written again. */
    @Synchronized
    fun restored(account: ULong) {
        unrestored -= account
    }

    /**
     * Keeps [state] for [account]; false when it is not kept: too long, not numbers, or a state still
     * to be given back (it is not written over).
     */
    @Synchronized
    fun save(account: ULong, state: String): Boolean {
        val file = File(groups, account.toString())
        if (state.length > MAX_STATE || !plain(state)) return false
        if (account in unrestored && file.exists()) return false
        return write(file, state)
    }

    @Synchronized
    fun remove(account: ULong) {
        File(groups, account.toString()).delete()
    }

    /**
     * Notes the owner's swipe before anything else is done with it. A summary's swipe takes the
     * group's kept state with it (what it stood for, no more) and the group is no longer kept; null when
     * there is nothing kept to sweep. So is a swipe of a summary that showed another state ([stood],
     * its [stateMark]) than the one kept: newer mail has a summary of its own by now, which counts
     * what was swept too, and nothing the owner was not shown is swept.
     */
    @Synchronized
    fun sweep(account: ULong, message: ULong?, stood: Int = 0): Sweep? {
        val state = if (message == null) read(File(groups, account.toString()))?.takeIf { plain(it) } else ""
        if (message == null && (state.isNullOrEmpty() || stateMark(state) != stood)) return null
        val sweep = Sweep(account, message, state.orEmpty())
        val all = (pending() + sweep).takeLast(MOST_SWEEPS)
        if (!write(sweeps, all.joinToString("") { line(it) + "\n" })) return sweep
        if (message == null) File(groups, account.toString()).delete()
        return sweep
    }

    /** The swipes the core has not heard of, oldest first. */
    @Synchronized
    fun pending(): List<Sweep> = read(sweeps, MAX_SWEEPS_FILE).orEmpty().lines().take(MOST_SWEEPS).mapNotNull(::parse)

    /** The core heard of [sweep]. */
    @Synchronized
    fun done(sweep: Sweep) {
        val rest = pending().toMutableList()
        if (!rest.remove(sweep)) return
        if (rest.isEmpty()) sweeps.delete() else write(sweeps, rest.joinToString("") { line(it) + "\n" })
    }

    private fun line(sweep: Sweep): String =
        if (sweep.message == null) "G ${sweep.account} ${sweep.state}" else "M ${sweep.account} ${sweep.message}"

    private fun parse(line: String): Sweep? {
        val part = line.split(' ', limit = 3)
        val account = part.getOrNull(1)?.toULongOrNull() ?: return null
        return when (part.getOrNull(0)) {
            "M" -> part.getOrNull(2)?.toULongOrNull()?.let { Sweep(account, it, "") }
            "G" -> part.getOrNull(2)?.takeIf { it.isNotEmpty() && it.length <= MAX_STATE && plain(it) }
                ?.let { Sweep(account, null, it) }
            else -> null
        }
    }

    private fun plain(text: String): Boolean = text.all { it in '0'..'9' || it == '.' || it == ',' }

    private fun read(file: File, most: Int = MAX_STATE): String? =
        try {
            if (!file.isFile || file.length() > most) null else file.readText(Charsets.US_ASCII)
        } catch (_: IOException) {
            null
        } catch (_: SecurityException) {
            null
        }

    /** Written beside the file and moved over it, so that a crash never leaves half of one. */
    private fun write(file: File, text: String): Boolean {
        val temp = File(dir, "${UUID.randomUUID()}.tmp")
        val written = try {
            file.parentFile?.mkdirs()
            dir.mkdirs()
            temp.writeText(text, Charsets.US_ASCII)
            temp.renameTo(file)
        } catch (_: IOException) {
            false
        } catch (_: SecurityException) {
            false
        }
        if (!written) temp.delete()
        return written
    }

    private companion object {
        /** The core's own limit on a state, with its few separators. */
        const val MAX_STATE = 256 * 1024 + 16
        const val MOST_GROUPS = 64

        // lean: the oldest swipe past these is dropped; it is only a count put right at the next change.
        const val MOST_SWEEPS = 512
        const val MAX_SWEEPS_FILE = 4 * 1024 * 1024
    }
}

/**
 * Gives the core back the groups the store kept and the screen still shows ([onScreen]); one nobody
 * shows is let go of. A group the core refuses (it is busy or closing) is tried again [TRIES] times,
 * and stays kept, not written over, when it is refused still.
 */
internal suspend fun restoreNoticeGroups(
    store: NoticeStore,
    onScreen: (ULong) -> Boolean,
    resume: suspend (ULong, String) -> Unit,
    wait: suspend (Long) -> Unit,
) {
    for ((account, state) in store.load()) {
        if (!onScreen(account)) {
            store.remove(account)
            store.restored(account)
        } else if (giveBack(account, state, resume, wait)) {
            store.restored(account)
        }
    }
}

private suspend fun giveBack(
    account: ULong,
    state: String,
    resume: suspend (ULong, String) -> Unit,
    wait: suspend (Long) -> Unit,
): Boolean {
    for (attempt in 1..TRIES) {
        try {
            resume(account, state)
            return true
        } catch (_: CoreException) {
            if (attempt < TRIES) wait(RETRY_MS)
        }
    }
    return false
}

/** Tells the core the swipes the store kept; one it refuses stays for the next start. */
internal suspend fun tellSweeps(
    store: NoticeStore,
    dismiss: suspend (ULong, ULong) -> Unit,
    forget: suspend (ULong, String) -> Unit,
) {
    for (sweep in store.pending()) tellSweep(store, sweep, dismiss, forget)
}

internal suspend fun tellSweep(
    store: NoticeStore,
    sweep: Sweep,
    dismiss: suspend (ULong, ULong) -> Unit,
    forget: suspend (ULong, String) -> Unit,
) {
    try {
        if (sweep.message == null) forget(sweep.account, sweep.state) else dismiss(sweep.account, sweep.message)
        store.done(sweep)
    } catch (_: CoreException) {
        // Kept: it is told again at the next start.
    }
}

private const val TRIES = 3
private const val RETRY_MS = 1_000L
