// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! An mbox file imported by its path (`file.import`, #3366), whatever its size: years of mail
//! exported in one file come to gigabytes.
//!
//! The file is read as a stream, a message at a time ([`MboxReader`]). Once the messages read hold
//! [`Caps::held`] bytes, their content goes to the content folder beside the mailbox file, as a
//! save would put it there, and what stays in memory is what an open mailbox holds of them: their
//! headers. Nothing goes into the mailbox before the whole file is read ([`Read`], put in by
//! [`crate::io::import_read`] in one step), so an import that fails or is cancelled leaves it as it
//! was; content already written is named by nothing, and a sweep of a later start removes it.
//!
//! The reading takes no `Session`: the window does it on a thread. The file is hostile: a message
//! over [`Caps::message`] bytes is passed over and counted, as are the messages after the most one
//! import takes ([`Caps::messages`], [`Caps::headers`]), and all of that is said. Those that are in
//! the folder already count for nothing, so that importing the file again brings the rest.

use std::io::{BufRead, BufReader, Read as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use mailcraft_mime_model::{MboxItem, MboxReader};
use mailcraft_model::{AccountKind, Id, Message};
use serde_json::Value;

use crate::cmd::fail;
use crate::cmd::imported_dupes::Twins;
use crate::io::{Format, MAX_FILE, MAX_IMPORT_MESSAGES};
use crate::{CmdError, Session};

/// How far the reading of a file has come, and whether its owner has had enough: shared between
/// the thread that reads and the window that shows it.
#[derive(Default)]
pub struct Progress {
    read: AtomicU64,
    total: AtomicU64,
    messages: AtomicU64,
    cancelled: AtomicBool,
}

impl Progress {
    /// Ask the reading to stop: it ends with an error, and nothing has changed.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// (bytes read, bytes there are, messages read) so far.
    pub fn counts(&self) -> (u64, u64, u64) {
        (self.read.load(Ordering::Relaxed), self.total.load(Ordering::Relaxed), self.messages.load(Ordering::Relaxed))
    }
}

/// What one import holds and takes at most.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Caps {
    /// Bytes of one message: a longer one is passed over.
    pub(crate) message: usize,
    /// Messages that come in.
    pub(crate) messages: usize,
    /// Bytes of the file whose messages are held whole before their content goes to disk.
    pub(crate) held: u64,
    /// Bytes the headers of all of them may come to in memory.
    pub(crate) headers: u64,
}

/// A file to read, with what of the mailbox its reading needs to know.
pub struct Job {
    path: PathBuf,
    name: String,
    folder: Id,
    /// The mailbox file, when there is one: content goes beside it.
    keep_at: Option<PathBuf>,
    /// The mail that is there already.
    have: Twins,
    /// A rule reads the header of mail on this computer as it came (else the mailbox drops it).
    keep_header: bool,
    caps: Caps,
}

/// An mbox file read, waiting to be put into the mailbox ([`crate::io::import_read`]).
pub struct Read {
    pub(crate) name: String,
    pub(crate) folder: Id,
    pub(crate) keep_at: Option<PathBuf>,
    pub(crate) messages: Vec<Arc<Message>>,
    /// Left out as they are in the folder already, or twice in the file.
    pub(crate) already: usize,
    /// Passed over: larger than one message may be.
    pub(crate) too_large: usize,
    /// Not looked at, after the most one import takes.
    pub(crate) not_read: usize,
}

/// Whether the file at `path`, called `name`, is an mbox: by its extension, else by its first bytes.
pub fn is_mbox(path: &Path, name: &str) -> bool {
    if let Some(format) = Format::from_extension(name) {
        return format == Format::Mbox;
    }
    let mut head = Vec::new();
    crate::io::regular_file(path).is_ok_and(|f| f.take(512).read_to_end(&mut head).is_ok()) && Format::detect(name, &head) == Some(Format::Mbox)
}

/// What reading the mbox file at `path` for `folder` (the default: as [`crate::io::import`]) takes.
/// Refused here, before anything is read: a folder mail can't go to, and a file too large to hold
/// in memory where there is no mailbox file to put its content beside.
pub fn job(s: &Session, path: &str, name: &str, folder: Option<Id>) -> Result<Job, CmdError> {
    let folder = crate::io::mail_aimed_at(&s.mailbox, s.view.folder, folder, true)?;
    let len = std::fs::metadata(path).map_err(|e| fail(format!("{path}: {e}")))?.len();
    if s.path.is_none() && len > MAX_FILE {
        return Err(failed!(
            "{path} is larger than {mb} MB, the most that is imported into a mailbox that isn't saved yet: save the mailbox to a file first, then import again",
            path = path.to_string(),
            mb = MAX_FILE >> 20
        ));
    }
    // No more than the mailbox can be opened with again.
    let mb = &s.mailbox;
    let items = [mb.messages.len(), mb.contacts.len(), mb.events.len(), mb.tasks.len(), mb.folders.len()].into_iter().fold(0, usize::saturating_add);
    let messages = MAX_IMPORT_MESSAGES.min(crate::store::max_json_items().saturating_sub(items));
    if messages == 0 {
        return Err(fail("this mailbox holds as many messages as it can: nothing was imported"));
    }
    Ok(Job {
        path: path.into(),
        name: name.to_string(),
        folder,
        keep_at: s.path.clone(),
        have: Twins::of(mb, &crate::io::looked_in(mb, folder)),
        keep_header: mb.accounts.iter().any(|a| a.kind == AccountKind::Local && mb.keeps_header_as_it_came(a.id)),
        caps: Caps { message: usize::try_from(MAX_FILE).unwrap_or(usize::MAX), messages, held: 64 << 20, headers: crate::store::headers_cap() },
    })
}

/// The file, counted in the progress and stopping when that is cancelled.
struct Counted<'a, R> {
    inner: R,
    progress: &'a Progress,
}

impl<R: std::io::Read> std::io::Read for Counted<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.progress.is_cancelled() {
            return Err(std::io::Error::other("cancelled"));
        }
        let n = self.inner.read(buf)?;
        self.progress.read.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

/// Read the file of `job`. The heavy part: no `Session`, so that a host runs it on a thread.
pub fn read(job: Job, progress: &Progress) -> Result<Read, CmdError> {
    let show = job.path.display().to_string();
    let file = crate::io::regular_file(&job.path).map_err(|e| fail(format!("{show}: {e}")))?;
    let stamp = |file: &std::fs::File| file.metadata().map(|m| (m.len(), m.modified().ok())).map_err(|e| fail(format!("{show}: {e}")));
    let before = stamp(&file)?;
    progress.total.store(before.0, Ordering::Relaxed);
    // (Never past the end it had: a file that keeps growing ends too.)
    let input = BufReader::with_capacity(1 << 20, Counted { inner: (&file).take(before.0), progress });
    let read = read_from(input, job, progress)?;
    if stamp(&file)? != before || progress.counts().0 != before.0 {
        return Err(failed!(
            "{path} changed while it was read, so nothing was imported: import it again once no other program writes to it",
            path = show
        ));
    }
    Ok(read)
}

/// [`read`], from any reader.
pub(crate) fn read_from(input: impl BufRead, job: Job, progress: &Progress) -> Result<Read, CmdError> {
    let Job { path, name, folder, keep_at, mut have, keep_header, caps } = job;
    let mut out = Read { name, folder, keep_at, messages: Vec::new(), already: 0, too_large: 0, not_read: 0 };
    // The messages from `whole` on are held whole; the file had `held` bytes of them.
    let (mut whole, mut held, mut headers, mut full) = (0usize, 0u64, 0u64, false);
    let mut mbox = MboxReader::new(input, caps.message);
    while let Some(item) = mbox.next() {
        let item = item.map_err(|e| if progress.is_cancelled() { fail("cancelled") } else { fail(format!("{}: {e}", path.display())) })?;
        if full {
            out.not_read += 1;
            continue;
        }
        let bytes = match item {
            MboxItem::Message(bytes) => bytes,
            MboxItem::TooLarge(_) => {
                out.too_large += 1;
                continue;
            }
        };
        progress.messages.fetch_add(1, Ordering::Relaxed);
        let mut m = mailcraft_mime_model::parse_fetched(&bytes);
        crate::io::from_a_file(&mut m);
        if !keep_header {
            (m.read_header, m.read_header_cut) = (String::new(), false);
        }
        if have.holds(&m) {
            out.already += 1;
            continue;
        }
        if out.messages.len() >= caps.messages {
            full = true;
            out.not_read += 1;
            mbox.only_count();
            continue;
        }
        have.add(&m);
        out.messages.push(Arc::new(m));
        held = held.saturating_add(bytes.len() as u64);
        drop(bytes);
        if held >= caps.held
            && let Some(at) = &out.keep_at
        {
            let batch = out.messages.get_mut(whole..).unwrap_or_default();
            crate::store::stash_messages(at, batch).map_err(fail)?;
            headers = batch.iter().map(|m| json_len(m)).fold(headers, u64::saturating_add);
            (whole, held) = (out.messages.len(), 0);
            if headers > caps.headers {
                full = true;
                mbox.only_count();
            }
        }
    }
    // (A file that never held that much goes to disk with the next save, as any import does.)
    if whole > 0
        && let Some(at) = &out.keep_at
    {
        crate::store::stash_messages(at, out.messages.get_mut(whole..).unwrap_or_default()).map_err(fail)?;
    }
    Ok(out)
}

/// How long `m` is as JSON: near what it takes in memory, whatever its headers hold.
fn json_len(m: &Message) -> u64 {
    struct Count(u64);
    impl std::io::Write for Count {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0 = self.0.saturating_add(buf.len() as u64);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut n = Count(0);
    let _ = serde_json::to_writer(&mut n, m);
    n.0
}

/// `file.import` of an mbox file by its path: read here and put in, in one go.
pub(crate) fn run(s: &mut Session, path: &str, name: &str, folder: Option<Id>) -> Result<Value, CmdError> {
    let read = read(job(s, path, name, folder)?, &Progress::default())?;
    crate::io::import_read(s, read)
}

#[cfg(test)]
impl Job {
    pub(crate) fn with_caps(mut self, change: impl FnOnce(&mut Caps)) -> Job {
        change(&mut self.caps);
        self
    }
}
