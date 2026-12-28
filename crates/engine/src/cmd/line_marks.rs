// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Contacts and events of a contacts or calendar server that an earlier version read with a `\r`,
//! in characters, at the end of their lines (#3439). Some servers write a Windows line break as
//! `\r\n` in characters, and the `\r` was kept. Their server doesn't send them again, as they
//! haven't changed there, so they are put right here, once the mailbox is opened.
//!
//! **From the server's own words.** What the server sent is kept beside the mailbox
//! ([`crate::dav_cards`], [`crate::dav_raw`]) and is read again: a text that differs from it by such
//! marks alone becomes what it says now. A path (`C:\reports`) stays, and nothing is guessed. An
//! event whose document isn't kept is asked for again; a contact without its card is anyway
//! ([`super::dav_contacts`]). Of a subscribed calendar nothing is kept: its file is asked for
//! whatever its server says of it having changed.
//!
//! **No change of the owner's.** The mailbox's items are put right in place: nothing is noted for a
//! server. Where a change waits to be sent, the server's copy it was made on is put right with it, so
//! that the two still differ in what the owner changed and in nothing else.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use mailcraft_model::contact_sync::{ContactChange, ContactChangeKind, ContactField};
use mailcraft_model::remote::{EventChange, EventChangeKind};
use mailcraft_model::{Contact, DavChange, Event, Id, Mailbox, Origin, origin_of};

use super::dav_sync::{keyed, raw, resource_of, tidy};
use crate::Session;

const MARK: &str = "\\r";

/// Whether `was` has marks, and is `now` but for them and the white space they stood at.
fn only_marks(was: &str, now: &str) -> bool {
    let bare = |text: &str| text.replace(MARK, "").split_whitespace().collect::<String>();
    was != now && was.contains(MARK) && bare(was) == bare(now)
}

/// What the owner made of a text that had marks at its line breaks (spaces, in a text of one
/// line), without them.
fn unmarked(text: &mut String) {
    if text.contains(MARK) {
        *text = text.replace("\\r\n", "\n").replace("\\r ", " ");
    }
}

/// Puts right what an earlier version read of the contacts and calendar servers' items. How many
/// were, with the subscribed calendars to be read again.
pub(super) fn put_right(s: &mut Session) -> usize {
    contacts(s).saturating_add(events(s)).saturating_add(subscriptions(&mut s.mailbox))
}

// ---- contacts -------------------------------------------------------------------------------

/// The texts of field `f` of a contact.
fn texts(f: ContactField, c: &mut Contact) -> Vec<&mut String> {
    match f {
        ContactField::DisplayName => vec![&mut c.display_name],
        ContactField::First => vec![&mut c.first],
        ContactField::Middle => vec![&mut c.middle],
        ContactField::Last => vec![&mut c.last],
        ContactField::Nickname => vec![&mut c.nickname],
        ContactField::Company => vec![&mut c.company],
        ContactField::Title => vec![&mut c.title],
        ContactField::Department => vec![&mut c.department],
        ContactField::Notes => vec![&mut c.notes],
        ContactField::Emails => c.emails.iter_mut().flat_map(|l| [&mut l.label, &mut l.value]).collect(),
        ContactField::Phones => c.phones.iter_mut().flat_map(|l| [&mut l.label, &mut l.value]).collect(),
        ContactField::Addresses => c
            .addresses
            .iter_mut()
            .flat_map(|a| [&mut a.label, &mut a.street, &mut a.city, &mut a.region, &mut a.postal_code, &mut a.country])
            .collect(),
        ContactField::Websites => c.websites.iter_mut().collect(),
        ContactField::Categories => c.categories.iter_mut().collect(),
        ContactField::Birthday => Vec::new(),
    }
}

/// The fields of `was`, the server's copy as it was read, that are `now`'s but for marks.
fn marked_fields(was: &mut Contact, now: &mut Contact) -> Vec<ContactField> {
    let differs = |f: &ContactField| {
        let (was, now) = (texts(*f, was), texts(*f, now));
        was.len() == now.len() && was.iter().zip(&now).any(|(a, b)| a != b) && was.iter().zip(&now).all(|(a, b)| a == b || only_marks(a, b))
    };
    ContactField::ALL.into_iter().filter(differs).collect()
}

/// The contact, when a text of it has marks.
fn marked((id, mut c): (Id, Contact)) -> Option<(Id, Contact)> {
    let any = ContactField::ALL.into_iter().any(|f| texts(f, &mut c).iter().any(|t| t.contains(MARK)));
    any.then_some((id, c))
}

/// `c`, which has the fields `right` as the server's copy `was` had them or as the owner changed
/// them since, with those of `now`.
fn put_contact(c: &mut Contact, right: &[ContactField], was: &Contact, now: &Contact) {
    for f in right {
        if f.differs(c, was) {
            texts(*f, c).into_iter().for_each(unmarked);
        } else {
            f.copy(now, c);
        }
    }
}

fn contacts(s: &mut Session) -> usize {
    let Some(file) = s.path.clone() else { return 0 };
    let ours = |mailbox: &Mailbox, o: &Origin| {
        origin_of(&o.id).is_some() && mailbox.account(o.account).is_some_and(mailcraft_model::Account::contacts_in_dav)
    };
    let noted: HashMap<Id, &ContactChange> = s.mailbox.contact_changes.iter().map(|n| (n.contact, n)).collect();
    // The server's copy of each: the one a waiting change was made on, else the contact.
    let bases = s.mailbox.contact_changes.iter().filter_map(|n| n.base.as_deref().map(|b| (n.contact, b)));
    let plain = s.mailbox.contacts.values().filter(|c| !noted.contains_key(&c.id)).map(|c| (c.id, &**c));
    let found: Vec<(Id, Contact)> =
        bases.chain(plain).filter(|(_, c)| ours(&s.mailbox, &c.origin)).map(|(id, c)| (id, c.clone())).filter_map(marked).collect();
    let mut done = 0usize;
    for (id, mut was) in found {
        let Some((etag, raw)) = crate::dav_cards::read_any(&file, was.origin.account, &was.origin.id) else { continue };
        let card = DavChange { href: was.origin.id.clone(), etag, raw: Some(raw), gone: false };
        let Some((mut now, _)) = super::dav_contacts::person_of(&card) else { continue };
        let right = marked_fields(&mut was, &mut now);
        if right.is_empty() {
            continue;
        }
        done = done.saturating_add(1);
        if let Ok(c) = s.mailbox.contact_mut(id) {
            put_contact(c, &right, &was, &now);
        }
        if let Some(note) = s.mailbox.contact_changes.iter_mut().find(|n| n.contact == id) {
            let unsure = note.unsure.as_deref_mut().into_iter().flat_map(|u| [u.sent.as_deref_mut(), u.card.as_deref_mut()]).flatten();
            for c in note.base.as_deref_mut().into_iter().chain(unsure) {
                put_contact(c, &right, &was, &now);
            }
        }
        // (Whoever took the marks out by hand has nothing left to send.)
        let Some(here) = s.mailbox.contact(id).cloned() else { continue };
        s.mailbox.contact_changes.retain_mut(|n| {
            let Some(base) = n.base.as_deref().filter(|_| n.contact == id && n.kind == ContactChangeKind::Change) else { return true };
            n.fields = ContactField::changed(base, &here);
            !n.fields.is_empty() || n.unsure.is_some()
        });
    }
    done
}

// ---- events ---------------------------------------------------------------------------------

/// The texts of an event that are read from a document's own.
const TEXTS: [fn(&mut Event) -> &mut String; 3] = [|e| &mut e.title, |e| &mut e.location, |e| &mut e.description];

fn marked_event(e: &Event) -> bool {
    [&e.title, &e.location, &e.description].into_iter().chain(&e.categories).any(|t| t.contains(MARK))
}

/// `e`, which has the texts of the server's copy `was` or what the owner made of them since, with
/// those of `now` that differ by marks alone. Whether any did.
fn put_event(e: &mut Event, was: &Event, now: &Event) -> bool {
    let (mut was, mut now, mut any) = (was.clone(), now.clone(), false);
    for text in TEXTS {
        if !only_marks(text(&mut was), text(&mut now)) {
            continue;
        }
        any = true;
        if text(e) == text(&mut was) {
            text(e).clone_from(text(&mut now));
        } else {
            unmarked(text(e));
        }
    }
    if only_marks(&was.categories.join("\n"), &now.categories.join("\n")) {
        any = true;
        if e.categories == was.categories {
            e.categories = now.categories;
        }
    }
    any
}

/// The events of the document kept for `href`, by the names they are kept under.
fn document(s: &Session, file: &Path, account: Id, href: &str) -> Option<HashMap<String, Event>> {
    let raw = raw::read(file, account, href, "")?;
    let mut events = keyed(href, mailcraft_ical::parse(&raw, &super::remote::offset_of(s)).events);
    events.iter_mut().for_each(|(_, e)| tidy(e));
    Some(events.into_iter().collect())
}

fn events(s: &mut Session) -> usize {
    let Some(file) = s.path.clone() else { return 0 };
    let calendars: HashSet<Id> = s.mailbox.calendars.iter().filter(|c| super::remote::from_dav(&s.mailbox, c)).map(|c| c.id).collect();
    let noted: HashSet<Id> = s.mailbox.event_changes.iter().filter(|c| c.base.is_some()).map(|c| c.event).collect();
    let bases = s.mailbox.event_changes.iter().filter_map(|c| c.base.as_deref().map(|b| (c.event, b)));
    let plain = s.mailbox.events.values().filter(|e| !noted.contains(&e.id)).map(|e| (e.id, &**e));
    let found: Vec<(Id, Event)> = bases
        .chain(plain)
        .filter(|(_, e)| calendars.contains(&e.calendar) && !e.origin.id.is_empty() && marked_event(e))
        .map(|(id, e)| (id, e.clone()))
        .collect();
    // (A series and its changed days are of one document.)
    let mut read: HashMap<(Id, String), Option<HashMap<String, Event>>> = HashMap::new();
    let mut done = 0usize;
    for (id, was) in found {
        let (account, href) = (was.origin.account, resource_of(&was.origin.id).to_string());
        let events = read.entry((account, href)).or_insert_with_key(|(account, href)| document(s, &file, *account, href));
        let Some(now) = events.as_ref().and_then(|events| events.get(&was.origin.id)) else {
            // (Without an ETag it is read again as it is.)
            if !was.origin.change_key.is_empty() {
                s.want_document(&was);
            }
            continue;
        };
        if !put_event(&mut was.clone(), &was, now) {
            continue;
        }
        done = done.saturating_add(1);
        if let Ok(e) = s.mailbox.event_mut(id) {
            put_event(e, &was, now);
        }
        let of_it = |c: &&mut EventChange| c.event == id;
        for change in s.mailbox.event_changes.iter_mut().filter(of_it) {
            for e in change.base.as_deref_mut().into_iter().chain(&mut change.tried) {
                put_event(e, &was, now);
            }
        }
        // (Whoever took the marks out by hand has nothing left to send.)
        let Some(here) = s.mailbox.event(id).cloned() else { continue };
        let offset_at = super::remote::offset_of(s);
        s.mailbox.event_changes.retain(|c| {
            let sent = c.event != id || c.kind != EventChangeKind::Update || !c.tried.is_empty() || c.asked;
            sent || c.base.as_deref().is_none_or(|base| !super::remote::changed_fields(base, &here, &offset_at).is_empty())
        });
    }
    done
}

/// The subscribed calendars with marks in them are read again at their next look, changed or not.
fn subscriptions(mailbox: &mut Mailbox) -> usize {
    let found: HashSet<Id> = mailbox.events.values().filter(|e| marked_event(e)).map(|e| e.calendar).collect();
    let mut asked = 0usize;
    for subscription in mailbox.calendars.iter_mut().filter(|c| found.contains(&c.id)).filter_map(|c| c.subscription.as_mut()) {
        if !(subscription.etag.is_empty() && subscription.last_modified.is_empty()) {
            (subscription.etag, subscription.last_modified) = (String::new(), String::new());
            asked = asked.saturating_add(1);
        }
    }
    asked
}

#[cfg(test)]
#[path = "line_marks_tests.rs"]
mod tests;
