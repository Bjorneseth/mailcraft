// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The phone's new-mail notifications, one group for each account (#3401).
//!
//! The group stands for the mail it told of that is still unread where it arrived: its summary
//! (key: the account's number, title: the account, body: how many) is told again, in place, as
//! the group changes, and up to [`POSTED`] of its newest messages have a notification of their
//! own (with their buttons). A message read, moved or deleted leaves the group at once
//! ([`Notices::settle`]); an empty group is cancelled. The group's state is in memory; the
//! summary carries it as text ([`NoticeGroup::state`]) for the app to keep with the notification
//! and give back after a restart ([`Notices::resume`]), so nothing is counted twice and nothing
//! left on the screen is forgotten.
//!
//! With the owner's privacy switch the group is one notification that says "New mail" and
//! nothing else: no sender, subject, count or account name.

use std::collections::BTreeMap;

use mailcraft_engine::Session;
use mailcraft_engine::arrivals::Arrival;

use crate::sync::{NAME_CHARS, SUBJECT_CHARS};
use crate::{Event, NoticeGroup, NotificationRecord, NotificationTopic, NotifiedMessage};

/// How many messages of a group have a notification of their own.
const POSTED: usize = 3;
/// How many messages a group follows (to take them out when read); beyond that it only counts.
const MOST_HELD: usize = 200;
/// The longest state text read back.
const MOST_STATE: usize = 16 * 1024;

/// A message the group stands for, and the folder it was told of in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Held {
    id: u64,
    folder: u64,
    /// It has a notification of its own.
    posted: bool,
    /// A rule's alert: it stays until moved or deleted, read or not.
    rule: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Group {
    held: Vec<Held>,
    /// Messages beyond [`MOST_HELD`]: counted, no longer followed.
    extra: u64,
    /// Its summary on the screen says less than it stands for: told again at the next settling.
    stale: bool,
}

impl Group {
    fn count(&self) -> u64 {
        u64::try_from(self.held.len()).unwrap_or(u64::MAX).saturating_add(self.extra)
    }

    fn state(&self) -> String {
        let held: Vec<String> = self.held.iter().map(|h| format!("{}.{}.{}", h.id, h.folder, u8::from(h.posted) | u8::from(h.rule) << 1)).collect();
        format!("{}|{}", self.extra, held.join(","))
    }

    /// What [`Group::state`] wrote; anything else is nothing.
    fn parse(state: &str) -> Option<Group> {
        if state.len() > MOST_STATE {
            return None;
        }
        let (extra, held) = state.split_once('|')?;
        let mut group = Group { extra: extra.parse().ok()?, ..Default::default() };
        for part in held.split(',').filter(|p| !p.is_empty()) {
            let mut n = part.split('.');
            let (id, folder, flags) = (n.next()?.parse().ok()?, n.next()?.parse().ok()?, n.next()?.parse::<u8>().ok()?);
            if n.next().is_some() || group.held.len() >= MOST_HELD {
                return None;
            }
            group.held.push(Held { id, folder, posted: flags & 1 != 0, rule: flags & 2 != 0 });
        }
        Some(group)
    }
}

/// The groups of the accounts that have one.
#[derive(Debug, Default)]
pub(crate) struct Notices {
    groups: BTreeMap<u64, Group>,
}

impl Notices {
    /// New mail (`found`) joins its account's group; what to tell of it. A message the group
    /// stands for already is not counted again.
    pub(crate) fn add(&mut self, session: &Session, found: &[Arrival], only_new_mail: bool) -> Vec<Event> {
        let lang = session.interface_language;
        let mut events = Vec::new();
        let mut news: BTreeMap<u64, Vec<&Arrival>> = BTreeMap::new();
        for a in found {
            let group = self.groups.entry(a.account).or_default();
            if group.held.iter().any(|h| h.id == a.message) {
                continue;
            }
            group.held.push(Held { id: a.message, folder: a.folder, posted: false, rule: a.rule });
            news.entry(a.account).or_default().push(a);
        }
        for (account, arrived) in news {
            let Some(group) = self.groups.get_mut(&account) else { continue };
            if !only_new_mail {
                for a in arrived.iter().rev().take(POSTED).rev() {
                    if let Some(h) = group.held.iter_mut().find(|h| h.id == a.message) {
                        h.posted = true;
                    }
                    let sender = mailcraft_names::shown(&a.sender, NAME_CHARS);
                    let subject = mailcraft_names::shown(&a.subject, SUBJECT_CHARS);
                    events.push(Event::Notification {
                        notification: NotificationRecord {
                            key: a.message,
                            topic: NotificationTopic::Mail,
                            title: if sender.is_empty() { lang.t("New message").to_string() } else { sender },
                            body: if subject.is_empty() { lang.t("(no subject)").to_string() } else { subject },
                            message: Some(NotifiedMessage { id: a.message, folder: a.folder }),
                            group: Some(NoticeGroup { account, summary: false, quiet: false, state: String::new() }),
                        },
                    });
                }
            }
            // Only the newest few keep a notification; a flood is counted, and only so many followed.
            let mut posted = group.held.iter().filter(|h| h.posted).count();
            for h in group.held.iter_mut().filter(|h| h.posted) {
                if posted <= POSTED {
                    break;
                }
                h.posted = false;
                posted -= 1;
                events.push(Event::NoticeCancelled { account, message: Some(h.id) });
            }
            while group.held.len() > MOST_HELD {
                let gone = group.held.remove(0);
                group.extra = group.extra.saturating_add(1);
                if gone.posted {
                    events.push(Event::NoticeCancelled { account, message: Some(gone.id) });
                }
            }
            // The children sound; the summary does too only when it is all there is to hear.
            events.push(summary(session, account, group, only_new_mail, !only_new_mail));
        }
        events
    }

    /// Take out of every group what was read, moved or deleted (here or on another device, as
    /// far as the mailbox knows), and tell of what changed; an empty group is cancelled.
    pub(crate) fn settle(&mut self, session: &Session, only_new_mail: bool) -> Vec<Event> {
        let mut events = Vec::new();
        for (&account, group) in &mut self.groups {
            let before = group.held.len();
            group.held.retain(|h| {
                let here = session.mailbox.message(h.id).is_some_and(|m| m.folder == h.folder && (h.rule || !m.read));
                if !here && h.posted {
                    events.push(Event::NoticeCancelled { account, message: Some(h.id) });
                }
                here
            });
            if group.held.len() == before && !group.stale {
                continue;
            }
            group.stale = false;
            // lean: those beyond MOST_HELD go with the last one followed, read or not: a count that nothing
            // could take down would stay for good. Follow them all if anybody gets that many at once.
            if group.held.is_empty() {
                events.push(Event::NoticeCancelled { account, message: None });
            } else {
                events.push(summary(session, account, group, only_new_mail, true));
            }
        }
        self.groups.retain(|_, g| !g.held.is_empty());
        events
    }

    /// The owner swept one message's notification away: it is no longer counted in its group.
    pub(crate) fn dismiss(&mut self, session: &Session, account: u64, message: u64, only_new_mail: bool) -> Vec<Event> {
        let Some(group) = self.groups.get_mut(&account) else { return Vec::new() };
        let before = group.held.len();
        group.held.retain(|h| h.id != message);
        if group.held.len() == before {
            return Vec::new();
        }
        if group.held.is_empty() {
            self.groups.remove(&account);
            return vec![Event::NoticeCancelled { account, message: None }];
        }
        vec![summary(session, account, group, only_new_mail, true)]
    }

    /// The owner swept the group away: what it stood for is not told of again.
    pub(crate) fn forget(&mut self, account: u64) {
        self.groups.remove(&account);
    }

    /// A group the app kept (the summary's state) from before a restart. Mail told of since then,
    /// before the app gave it back, stays in the group with it; it is settled at the next change.
    /// What to take off the screen: the notifications of messages there is no room to follow.
    pub(crate) fn resume(&mut self, account: u64, state: &str) -> Vec<Event> {
        let mut events = Vec::new();
        let Some(mut group) = Group::parse(state) else { return events };
        if let Some(since) = self.groups.remove(&account) {
            group.held.retain(|h| !since.held.iter().any(|s| s.id == h.id));
            group.held.extend(since.held);
            let over = group.held.len().saturating_sub(MOST_HELD);
            let gone = group.held.drain(..over).filter(|h| h.posted);
            events.extend(gone.map(|h| Event::NoticeCancelled { account, message: Some(h.id) }));
            // (The larger, not both: the state may be the one this run told of.)
            group.extra = group.extra.max(since.extra).saturating_add(u64::try_from(over).unwrap_or(u64::MAX));
            group.stale = true;
        }
        self.groups.insert(account, group);
        events
    }
}

/// The group's summary: the account and how many, or with `only_new_mail` "New mail" and nothing else.
fn summary(session: &Session, account: u64, group: &Group, only_new_mail: bool, quiet: bool) -> Event {
    let lang = session.interface_language;
    let (title, body) = if only_new_mail {
        (lang.t("New mail").to_string(), String::new())
    } else {
        let name = session.mailbox.account(account).map(|a| if a.name.is_empty() { a.email.clone() } else { a.name.clone() }).unwrap_or_default();
        let count = group.count();
        let body = mailcraft_i18n::fmt(lang.tn(count, "{n} new message", "{n} new messages"), &[("n", &count.to_string())]);
        (mailcraft_names::shown(&name, NAME_CHARS), body)
    };
    Event::Notification {
        notification: NotificationRecord {
            key: account,
            topic: NotificationTopic::Mail,
            title,
            body,
            message: None,
            group: Some(NoticeGroup { account, summary: true, quiet, state: group.state() }),
        },
    }
}
