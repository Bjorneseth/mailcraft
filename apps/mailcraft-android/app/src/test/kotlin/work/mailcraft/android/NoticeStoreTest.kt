// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
package work.mailcraft.android

import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import uniffi.mailcraft_mobile.CoreException

/** What the app keeps of its new-mail groups, and of the sweeps not yet told to the core (#3401). */
class NoticeStoreTest {
    @get:Rule
    val folder = TemporaryFolder()

    private fun store(): NoticeStore = NoticeStore(File(folder.root, "notices"))

    @Test
    fun aStateIsKeptAndReadBackByAnotherRun() {
        store().save(3uL, "5.1.1,6.1.0,")
        assertEquals(listOf(3uL to "5.1.1,6.1.0,"), store().load().map { it.account to it.state })
    }

    @Test
    fun aMissingOrDamagedFileIsNothing() {
        assertEquals(emptyList<Kept>(), store().load())
        val dir = File(folder.root, "notices/groups").apply { mkdirs() }
        File(dir, "3").writeText("not a state\nM 3 4")
        File(dir, "4").writeBytes(ByteArray(10) { 0xFF.toByte() })
        File(dir, "x").writeText("1.1.1,")
        File(dir, "5").writeText("")
        assertEquals(emptyList<Kept>(), store().load())
        // (The sweeps file written larger than it may be read is nothing too.)
        File(folder.root, "notices/sweeps").writeText("junk\nM x y\nG 3\n\u0000\nM 3 -4\n")
        assertEquals(emptyList<Sweep>(), store().pending())
    }

    @Test
    fun aStateTooLongOrWithOtherTextIsRefused() {
        val s = store()
        assertFalse(s.save(3uL, "1.1.1,".repeat(100_000)))
        assertFalse(s.save(3uL, "1.1.1,\nM 3 4"))
        assertTrue(s.load().isEmpty())
    }

    @Test
    fun aGroupGivenUpIsGoneWithItsOlderState() {
        val s = store()
        s.save(3uL, "5.1.1,")
        s.save(3uL, "5.1.1,6.1.1,")
        s.remove(3uL)
        assertNull(store().current(3uL))
        assertNull(s.sweep(3uL, null, stateMark("5.1.1,")))
    }

    @Test
    fun aGroupNotYetGivenBackIsKeptBesideTheNewOneAndACancellationLeavesIt() {
        File(folder.root, "notices/groups").apply { mkdirs() }
        File(folder.root, "notices/groups/3").writeText("5.1.1,6.1.1,")
        val s = store()
        val kept = s.load()
        assertEquals(listOf(3uL to "5.1.1,6.1.1,"), kept.map { it.account to it.state })
        // New mail is written and shown at once; the cancellation of the new group takes only the new one.
        assertTrue(s.save(3uL, "9.1.1,"))
        s.remove(3uL)
        assertNull(s.current(3uL))
        assertTrue(s.save(3uL, "9.1.1,"))
        // Another start before it was given back: both come back, and the core merges them.
        val next = store().load().map { it.state }.sorted()
        assertEquals(listOf("5.1.1,6.1.1,", "9.1.1,"), next)
        s.restored(kept[0])
        assertEquals(listOf("9.1.1,"), store().load().map { it.state })
    }

    @Test
    fun aLateSwipeOfAnOlderSummarySweepsExactlyWhatItStoodFor() {
        val s = store()
        s.save(3uL, "5.1.1,")
        val old = stateMark("5.1.1,")
        s.save(3uL, "5.1.1,6.1.1,")
        // The older summary is swiped before the newer one is shown: only its own message is swept.
        val sweep = s.sweep(3uL, null, old)
        assertEquals(Sweep(3uL, null, "5.1.1,"), sweep)
        assertEquals("5.1.1,6.1.1,", s.current(3uL))
        // The newer one still sweeps all it stood for; a state never shown sweeps nothing.
        assertEquals(Sweep(3uL, null, "5.1.1,6.1.1,"), s.sweep(3uL, null, stateMark("5.1.1,6.1.1,")))
        assertNull(s.current(3uL))
        s.save(3uL, "7.1.1,")
        assertNull(s.sweep(3uL, null, stateMark("8.1.1,")))
        assertEquals("7.1.1,", s.current(3uL))
    }

    @Test
    fun theSweepsWaitingAreFewAndTheOldestGoFirst() {
        val s = store()
        repeat(1_000) { s.sweep(3uL, it.toULong()) }
        val kept = store().pending()
        assertEquals(512, kept.size)
        assertEquals(488uL, kept.first().message)
        assertEquals(999uL, kept.last().message)
    }

    @Test
    fun theSweepsWaitingNeverOutgrowWhatIsReadBack() {
        val s = store()
        val big = "1.1.1,".repeat(40_000)
        for (account in 1uL..30uL) {
            s.save(account, big)
            s.sweep(account, null, stateMark(big))
        }
        val kept = store().pending()
        assertTrue(File(folder.root, "notices/sweeps").length() <= 4L * 1024 * 1024)
        assertTrue(kept.isNotEmpty())
        assertEquals(30uL, kept.last().account)
    }

    @Test
    fun groupsAreGivenBackOnlyWhileOnTheScreenAndRetriedWhenRefused() = runBlocking {
        val s = store()
        s.save(3uL, "5.1.1,")
        s.save(4uL, "6.1.1,")
        val tried = mutableListOf<Pair<ULong, String>>()
        var refused = 2
        val waits = mutableListOf<Long>()
        restoreNoticeGroups(
            store = s,
            onScreen = { it == 3uL },
            resume = { account, state ->
                tried += account to state
                if (refused-- > 0) throw CoreException.Failed("busy")
            },
            wait = { waits += it },
        )
        assertEquals(listOf(3uL to "5.1.1,", 3uL to "5.1.1,", 3uL to "5.1.1,"), tried)
        assertEquals(2, waits.size)
        // Both were given back or let go: nothing is left to give back.
        assertTrue(store().load().isEmpty())
    }

    @Test
    fun aRefusedGroupStaysKeptForTheNextStartAndTheNewOneIsWritten() = runBlocking {
        store().save(3uL, "5.1.1,")
        val again = store()
        restoreNoticeGroups(again, { true }, { _, _ -> throw CoreException.Failed("closing") }, {})
        assertTrue(again.save(3uL, "9.1.1,"))
        assertEquals(listOf("5.1.1,", "9.1.1,"), store().load().map { it.state }.sorted())
    }

    @Test
    fun sweepsWaitingAreToldAfterTheGroupsAreGivenBack() = runBlocking {
        val s = store()
        s.save(3uL, "5.1.1,6.1.1,")
        s.sweep(3uL, 6uL)
        s.save(4uL, "7.1.1,")
        s.sweep(4uL, null, stateMark("7.1.1,"))
        val told = mutableListOf<String>()
        val again = store()
        restoreNoticeGroups(again, { true }, { a, st -> told += "resume $a $st" }, {})
        tellSweeps(again, dismiss = { a, m -> told += "dismiss $a $m" }, forget = { a, st -> told += "forget $a $st" })
        assertEquals(listOf("resume 3 5.1.1,6.1.1,", "dismiss 3 6", "forget 4 7.1.1,"), told)
        assertTrue(store().pending().isEmpty())
    }

    @Test
    fun aSweepStaysPendingWhileItsGroupIsNotGivenBack() = runBlocking {
        val s = store()
        s.save(3uL, "5.1.1,6.1.1,")
        s.sweep(3uL, 6uL)
        val again = store()
        restoreNoticeGroups(again, { true }, { _, _ -> throw CoreException.Failed("closing") }, {})
        tellSweeps(again, dismiss = { _, _ -> }, forget = { _, _ -> })
        assertEquals(1, store().pending().size)
        // Given back at the next start, it is told and done.
        val next = store()
        restoreNoticeGroups(next, { true }, { _, _ -> }, {})
        tellSweeps(next, dismiss = { _, _ -> }, forget = { _, _ -> })
        assertTrue(store().pending().isEmpty())
    }

    @Test
    fun aSweptMessageIsKeptUntilTheCoreHasHeard() {
        val s = store()
        s.save(3uL, "5.1.1,6.1.1,")
        val sweep = s.sweep(3uL, 6uL)
        assertEquals(Sweep(3uL, 6uL, ""), sweep)
        assertEquals(listOf(sweep), store().pending())
        s.done(requireNotNull(sweep))
        assertTrue(store().pending().isEmpty())
    }

    @Test
    fun aSweptSummaryKeepsWhatItStoodForAndTheGroupIsTakenAway() {
        val s = store()
        s.save(3uL, "5.1.1,6.1.1,")
        val sweep = s.sweep(3uL, null, stateMark("5.1.1,6.1.1,"))
        assertEquals(Sweep(3uL, null, "5.1.1,6.1.1,"), sweep)
        assertNull(store().current(3uL))
        assertEquals(listOf(sweep), store().pending())
        // Nothing kept, nothing to sweep.
        assertNull(s.sweep(4uL, null))
    }

    @Test
    fun aSweepTheCoreRefusedStaysForTheNextStart() = runBlocking {
        val s = store()
        s.save(3uL, "5.1.1,")
        s.sweep(3uL, 5uL)
        tellSweeps(s, dismiss = { _, _ -> throw CoreException.Failed("closing") }, forget = { _, _ -> })
        assertEquals(1, store().pending().size)
    }
}
