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
        assertEquals(listOf(3uL to "5.1.1,6.1.0,"), store().load())
    }

    @Test
    fun aMissingOrDamagedFileIsNothing() {
        assertEquals(emptyList<Pair<ULong, String>>(), store().load())
        val dir = File(folder.root, "notices/groups").apply { mkdirs() }
        File(dir, "3").writeText("not a state\nM 3 4")
        File(dir, "4").writeBytes(ByteArray(10) { 0xFF.toByte() })
        File(dir, "x").writeText("1.1.1,")
        File(dir, "5").writeText("")
        assertEquals(emptyList<Pair<ULong, String>>(), store().load())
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
    fun aGroupGivenUpIsGone() {
        val s = store()
        s.save(3uL, "5.1.1,")
        s.remove(3uL)
        assertTrue(store().load().isEmpty())
    }

    @Test
    fun aStateNotYetGivenBackIsNotWrittenOver() {
        File(folder.root, "notices/groups").apply { mkdirs() }
        File(folder.root, "notices/groups/3").writeText("5.1.1,6.1.1,")
        val s = store()
        s.load()
        assertFalse(s.save(3uL, "9.1.1,"))
        assertEquals(listOf(3uL to "5.1.1,6.1.1,"), store().load())
        s.restored(3uL)
        assertTrue(s.save(3uL, "9.1.1,"))
        assertEquals(listOf(3uL to "9.1.1,"), store().load())
        // An account with nothing kept is written at once.
        assertTrue(s.save(4uL, "1.1.1,"))
    }

    @Test
    fun aSweptMessageIsKeptUntilTheCoreHasHeard() {
        val s = store()
        s.save(3uL, "5.1.1,6.1.1,")
        val sweep = s.sweep(3uL, 6uL)
        assertEquals(Sweep(3uL, 6uL, ""), sweep)
        assertEquals(listOf(sweep), store().pending())
        s.done(sweep!!)
        assertTrue(store().pending().isEmpty())
    }

    @Test
    fun aSweptSummaryKeepsWhatItStoodForAndTheGroupIsTakenAway() {
        val s = store()
        s.save(3uL, "5.1.1,6.1.1,")
        val sweep = s.sweep(3uL, null, stateMark("5.1.1,6.1.1,"))
        assertEquals(Sweep(3uL, null, "5.1.1,6.1.1,"), sweep)
        assertTrue(store().load().isEmpty())
        assertEquals(listOf(sweep), store().pending())
        // Nothing kept, nothing to sweep.
        assertNull(s.sweep(4uL, null))
    }

    @Test
    fun theSweepsWaitingAreFewAndTheOldestGoFirst() {
        val s = store()
        repeat(1_000) { s.sweep(3uL, it.toULong()) }
        val kept = store().pending()
        assertTrue(kept.size <= 512)
        assertEquals(999uL, kept.last().message)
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
            store = store().also { it.load() },
            onScreen = { it == 3uL },
            resume = { account, state ->
                tried += account to state
                if (refused-- > 0) throw CoreException.Failed("busy")
            },
            wait = { waits += it },
        )
        assertEquals(listOf(3uL to "5.1.1,", 3uL to "5.1.1,", 3uL to "5.1.1,"), tried)
        assertEquals(2, waits.size)
        // The one nobody shows is let go; the other stays kept.
        assertEquals(listOf(3uL to "5.1.1,"), store().load())
    }

    @Test
    fun aRefusedGroupStaysKeptAndUnwrittenOver() = runBlocking {
        val s = store()
        s.save(3uL, "5.1.1,")
        val again = store()
        restoreNoticeGroups(again, { true }, { _, _ -> throw CoreException.Failed("closing") }, {})
        assertFalse(again.save(3uL, "9.1.1,"))
        assertEquals(listOf(3uL to "5.1.1,"), store().load())
    }

    @Test
    fun aLateSwipeOfAnOlderSummarySweepsNothing() {
        val s = store()
        s.save(3uL, "5.1.1,")
        val swiped = stateMark("5.1.1,")
        s.save(3uL, "5.1.1,6.1.1,")
        assertNull(s.sweep(3uL, null, swiped))
        assertTrue(s.pending().isEmpty())
        assertEquals(listOf(3uL to "5.1.1,6.1.1,"), store().load())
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
    fun aSweepTheCoreRefusedStaysForTheNextStart() = runBlocking {
        val s = store()
        s.save(3uL, "5.1.1,")
        s.sweep(3uL, 5uL)
        tellSweeps(s, dismiss = { _, _ -> throw CoreException.Failed("closing") }, forget = { _, _ -> })
        assertEquals(1, store().pending().size)
    }
}
