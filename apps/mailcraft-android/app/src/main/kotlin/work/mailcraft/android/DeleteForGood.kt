// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
package work.mailcraft.android

import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable

/** Asks before mail is deleted for good, in the desktop's words. */
@Composable
internal fun DeleteForGood(texts: Texts, question: DeleteQuestion, onAnswer: (Boolean) -> Unit) {
    AlertDialog(
        onDismissRequest = { onAnswer(false) },
        title = { Text(texts.t("Delete Permanently")) },
        text = { Text(deleteQuestionText(texts, question.forGood)) },
        confirmButton = { TextButton(onClick = { onAnswer(true) }) { Text(texts.t("Delete")) } },
        dismissButton = { TextButton(onClick = { onAnswer(false) }) { Text(texts.t("Cancel")) } },
    )
}

internal fun deleteQuestionText(texts: Texts, count: Int): String =
    if (count == 1) {
        texts.t("This message will be permanently deleted.") + " " +
            texts.t("It is removed from the mail server too, and that can't be undone.")
    } else {
        val n = count.toULong()
        texts.tn(n, "{n} message will be permanently deleted.", "{n} messages will be permanently deleted.") + " " +
            texts.t("They are removed from the mail server too, and that can't be undone.")
    }

/** The owner answered [question]: on [yes], exactly the messages it counted are deleted. */
internal suspend fun MailListController.answer(question: DeleteQuestion, yes: Boolean) {
    questionAnswered()
    if (yes) triage(Triage.Delete, emptyList(), question)
}

/**
 * What [triage] on [rows] of the list [query] would name, and how much of it a Delete would remove
 * for good; null when the core can't say either, and then nothing is done.
 */
internal suspend fun MailSource.planned(triage: Triage, query: MailQuery, rows: List<InboxRow>): DeleteQuestion? {
    val ids = idsOf(query, rows) ?: return null
    val forGood = if (triage == Triage.Delete) deletesForGood(ids) else 0
    return forGood?.let { DeleteQuestion(ids, it) }
}

/** This list with no offer to undo. */
internal fun MailListUi.withoutUndo(): MailListUi = if (notice?.notice?.undoable == true) copy(notice = null) else this
