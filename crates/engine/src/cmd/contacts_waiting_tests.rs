// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Entries of a contact that wait here for a place on its server (#3113): never lost silently,
//! and never the reason one the server deleted goes back to it.

use std::collections::BTreeSet;

use mailcraft_model::contact_sync::{
    ContactChange, ContactField, ContactOp, ContactOutcome, ContactResult, ContactsUpload, ContactsUploaded, MAX_CONTACT_CHANGES,
    RemoteContactFolder, ews_places, graph_places,
};
use mailcraft_model::remote::{ContactsDownload, RemoteContact};
use mailcraft_model::{Id, Labeled, Mailbox};
use proptest::prelude::*;
use serde_json::{Value, json};

use crate::Session;

const NOW: i64 = 1_790_000_000;
const EMAIL: &str = "ada@example.org";
/// The contact of the notes that fill the queue.
const FILLER: Id = 9_999_999;

/// A session with one account, and Bo as that account's server has him.
struct Rig {
    s: Session,
    account: Id,
    bo: Id,
    ews: bool,
    /// The server's Bo.
    emails: Vec<Labeled>,
    phones: Vec<Labeled>,
    notes: String,
    key: u32,
    /// Bo changed there since the last read of what changed.
    changed: bool,
    writable: bool,
}

impl Rig {
    fn new(ews: bool, emails: &[&str], phones: &[(&str, &str)]) -> Rig {
        let mut s = Session::at(crate::sample::mailbox(NOW, 0), NOW, 0);
        let mut account = json!({"email": EMAIL, "incoming": {"host": "outlook.example.org"}, "auth": "oauth2"});
        if ews {
            account =
                json!({"email": EMAIL, "kind": "exchange", "ews": {"url": "https://exchange.example.org/EWS/Exchange.asmx", "username": "ada"}});
        }
        let account = s.run("account.add", &account).unwrap()["id"].as_u64().unwrap();
        let mut rig = Rig {
            s,
            account,
            bo: 0,
            ews,
            emails: emails.iter().map(|e| Labeled::new("", *e)).collect(),
            phones: phones.iter().map(|(label, value)| Labeled::new(*label, *value)).collect(),
            notes: String::new(),
            key: 1,
            changed: true,
            writable: true,
        };
        rig.read(true);
        rig.bo = rig.s.mailbox.contacts.values().find(|c| c.first == "Bo").unwrap().id;
        rig
    }

    /// A read of the folder: the whole of it, or only what changed there since the last one.
    fn read(&mut self, whole: bool) {
        let bo = RemoteContact {
            id: "c-bo".into(),
            change_key: format!("k{}", self.key),
            first: "Bo".into(),
            emails: self.emails.clone(),
            phones: self.phones.clone(),
            notes: self.notes.clone(),
            ..Default::default()
        };
        let contacts = if whole || std::mem::take(&mut self.changed) { vec![bo] } else { Vec::new() };
        self.changed = false;
        let folder = Some(RemoteContactFolder { name: "Contacts".into(), writable: self.writable, ..Default::default() });
        let download = ContactsDownload { account: self.account, email: EMAIL.into(), complete: whole, contacts, folder, ..Default::default() };
        self.s.run("sync.applyContacts", &json!({"download": download})).unwrap();
    }

    fn change_there(&mut self, change: impl FnOnce(&mut Rig)) {
        change(self);
        self.key += 1;
        self.changed = true;
    }

    fn edit(&mut self, mut params: Value) -> bool {
        params["id"] = json!(self.bo);
        self.s.run("people.edit", &params).is_ok()
    }

    fn values(list: &[Labeled]) -> Vec<String> {
        list.iter().map(|e| e.value.clone()).collect()
    }

    fn emails_here(&self) -> Vec<String> {
        Rig::values(&self.s.mailbox.contact(self.bo).unwrap().emails)
    }

    fn phones_here(&self) -> Vec<String> {
        Rig::values(&self.s.mailbox.contact(self.bo).unwrap().phones)
    }

    /// The queue has no room for another note, or has again.
    fn fill(&mut self, full: bool) {
        self.s.mailbox.contact_changes.retain(|c| c.contact != FILLER);
        if full {
            let filler = ContactChange { account: self.account, contact: FILLER, ..Default::default() };
            self.s.mailbox.contact_changes.resize(MAX_CONTACT_CHANGES, filler);
        }
    }

    /// The change to Bo that is to go up now.
    fn op(&mut self) -> Option<ContactOp> {
        for change in &mut self.s.mailbox.contact_changes {
            change.next_try = 0;
        }
        let upload: ContactsUpload = serde_json::from_value(self.s.run("sync.contactChanges", &json!({"account": self.account})).unwrap()).unwrap();
        upload.ops.into_iter().find(|op| op.contact == self.bo)
    }

    /// The entries of `emails` the server has a place for.
    fn placed(&self, emails: &[Labeled]) -> Vec<Labeled> {
        let at = if self.ews {
            ews_places(emails, &[], &[], &[]).emails.into_iter().map(|(at, _)| at).collect()
        } else {
            graph_places(emails, &[], &[], &[]).emails
        };
        at.into_iter().map(|at| emails[at].clone()).collect()
    }

    /// The server answers `op`: it takes it, or `result`. What the owner is told.
    fn answer(&mut self, op: &ContactOp, result: ContactResult) -> Vec<String> {
        // (A change of a version it no longer has is refused.)
        let stale = op.values.change_key != format!("k{}", self.key);
        let result = if stale && result == ContactResult::Done { ContactResult::Refused } else { result };
        if result == ContactResult::Done {
            let emails = self.placed(&op.values.emails);
            self.change_there(|rig| {
                if op.fields.contains(&ContactField::Emails) {
                    rig.emails = emails;
                }
                if op.fields.contains(&ContactField::Phones) {
                    rig.phones = op.values.phones.clone();
                }
                if op.fields.contains(&ContactField::Notes) {
                    rig.notes = op.values.notes.clone();
                }
            });
        }
        let change_key = if result == ContactResult::Done { format!("k{}", self.key) } else { String::new() };
        let outcome = ContactOutcome { op: op.clone(), result, change_key, ..Default::default() };
        let uploaded = ContactsUploaded { account: self.account, email: EMAIL.into(), outcomes: vec![outcome], ..Default::default() };
        let applied = self.s.run("sync.applyContactChanges", &json!({"result": uploaded})).unwrap();
        applied["messages"].as_array().unwrap().iter().map(|m| m.as_str().unwrap().to_string()).collect()
    }

    /// Bo has `a`, `b` and `c` there and `d` kept here.
    fn with_a_fourth(ews: bool) -> Rig {
        let mut rig = Rig::new(ews, &["a@example.org", "b@example.org", "c@example.org"], &[]);
        let list = ["a", "b", "c", "d"].map(|n| json!({"label": "", "value": format!("{n}@example.org")}));
        assert!(rig.edit(json!({"emails": list})));
        let op = rig.op().unwrap();
        rig.answer(&op, ContactResult::Done);
        rig.read(false);
        assert_eq!(rig.emails_here(), ["a@example.org", "b@example.org", "c@example.org", "d@example.org"]);
        assert!(rig.op().is_none());
        rig
    }

    fn drop_there(&mut self, name: &str) {
        self.change_there(|rig| rig.emails.retain(|e| !e.value.starts_with(name)));
    }
}

/// Case 1: a number the server deleted while one kept here waited for its place is not sent back
/// by an edit of another number.
#[test]
fn a_deleted_number_is_not_sent_back_by_an_edit_of_another() {
    let (gone, kept, home) = ("+1 555 0100", "+1 555 0109", "+1 555 0120");
    let mut rig = Rig::new(false, &[], &[("mobile", gone), ("home", home)]);
    let list = |numbers: &[(&str, &str)]| json!({"phones": numbers.iter().map(|(l, v)| json!({"label": l, "value": v})).collect::<Vec<_>>()});
    assert!(rig.edit(list(&[("mobile", gone), ("home", home), ("mobile", kept)])));
    let op = rig.op().unwrap();
    rig.answer(&op, ContactResult::Done);
    rig.phones.truncate(2);
    rig.read(true);
    rig.fill(true);
    rig.change_there(|rig| rig.phones.retain(|p| p.value != gone));
    rig.read(false);
    assert!(rig.phones_here().contains(&kept.to_string()));
    // Room again. The owner changes the home number, and leaves the mobile ones as they show.
    rig.fill(false);
    let edited: Vec<Value> = rig
        .s
        .mailbox
        .contact(rig.bo)
        .unwrap()
        .phones
        .iter()
        .map(|p| json!({"label": p.label, "value": if p.value == home { "+1 555 0121" } else { p.value.as_str() }}))
        .collect();
    assert!(rig.edit(json!({"phones": edited})));
    let sent = Rig::values(&rig.op().unwrap().values.phones);
    assert!(!sent.contains(&gone.to_string()), "the server deleted it: {sent:?}");
    assert!(sent.contains(&kept.to_string()) && sent.contains(&"+1 555 0121".to_string()), "{sent:?}");
}

/// Case 2: an address that waits goes up once it can, though its contact isn't read again (a delta
/// read brings only what changed): at the next read of the folder, or as answers make room.
#[test]
fn a_waiting_address_goes_up_though_the_contact_isnt_read_again() {
    for (ews, shut) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut rig = Rig::with_a_fourth(ews);
        (rig.writable, rig.changed) = (!shut, true);
        rig.fill(!shut);
        rig.drop_there("b");
        rig.read(false);
        assert!(rig.emails_here().contains(&"d@example.org".to_string()));
        assert!(rig.op().is_none(), "it can't go up yet");
        rig.writable = true;
        rig.fill(false);
        rig.read(false);
        let op = rig.op().expect("noted, though Bo wasn't read again");
        assert_eq!(Rig::values(&op.values.emails), ["a@example.org", "c@example.org", "d@example.org"], "ews {ews} shut {shut}");
    }
}

/// Case 3: the server refuses the change that gives an address kept here its place: the address
/// stays here, waiting, and isn't sent again until something changed.
#[test]
fn a_refused_place_leaves_the_waiting_address_here() {
    for ews in [false, true] {
        let mut rig = Rig::with_a_fourth(ews);
        rig.drop_there("b");
        rig.read(false);
        let op = rig.op().unwrap();
        assert_eq!(rig.answer(&op, ContactResult::Refused).len(), 1, "said once");
        let left = ["a@example.org", "c@example.org", "d@example.org"];
        assert_eq!(rig.emails_here(), left);
        // Read again as it was: still here, and not sent over and over.
        for whole in [false, true, true] {
            rig.read(whole);
            assert_eq!(rig.emails_here(), left);
            assert!(rig.op().is_none(), "refused: not sent again by itself");
        }
        // The contact changed there: tried again, and taken.
        rig.change_there(|rig| rig.notes = "Met in May".into());
        rig.read(false);
        let op = rig.op().expect("tried again");
        rig.answer(&op, ContactResult::Done);
        rig.read(true);
        assert_eq!((rig.emails_here().as_slice(), Rig::values(&rig.emails).as_slice()), (&left.map(String::from)[..], &left.map(String::from)[..]));
        assert!(rig.op().is_none());
    }
}

/// A refusal of a change made to a copy the server no longer has says nothing of the copy it has
/// now: the address goes up again, to that one.
#[test]
fn a_refusal_of_an_older_copy_is_tried_again() {
    let mut rig = Rig::with_a_fourth(false);
    rig.drop_there("b");
    rig.read(false);
    let op = rig.op().unwrap();
    // Another place goes, and is read, while that change is on its way.
    rig.drop_there("c");
    rig.read(false);
    rig.answer(&op, ContactResult::Refused);
    assert_eq!(rig.emails_here(), ["a@example.org", "d@example.org"]);
    let op = rig.op().expect("tried again");
    assert_eq!(Rig::values(&op.values.emails), ["a@example.org", "d@example.org"], "without the one deleted there");
}

/// A mailbox saved before the record was kept (#3077) opens as it was: the address the server
/// deleted, held beside the one that waits, goes at the next read, and the one kept here goes up.
#[test]
fn a_mailbox_from_before_the_record_opens_and_goes_on() {
    for ews in [false, true] {
        let mut rig = Rig::with_a_fourth(ews);
        rig.drop_there("b");
        rig.s.mailbox.contact_mut(rig.bo).unwrap().emails = ["a", "c", "b", "d"].map(|n| Labeled::new("", format!("{n}@example.org"))).to_vec();
        let file = serde_json::to_string(&rig.s.mailbox).unwrap();
        assert!(!file.contains("\"waiting\""), "no record in it");
        rig.s = Session::at(serde_json::from_str::<Mailbox>(&file).unwrap(), NOW, 0);
        rig.read(false);
        assert_eq!(rig.emails_here(), ["a@example.org", "c@example.org", "d@example.org"]);
        assert_eq!(Rig::values(&rig.op().unwrap().values.emails), rig.emails_here());
    }
}

/// What waits is marked as kept on this computer alone until the server has it.
#[test]
fn a_waiting_address_is_marked_as_kept_here_only() {
    let mut rig = Rig::with_a_fourth(false);
    rig.drop_there("b");
    rig.read(false);
    let marked = |rig: &mut Rig| rig.s.run("people.get", &json!({"id": rig.bo})).unwrap()["localOnly"]["emails"].clone();
    assert_eq!(marked(&mut rig), json!([2]));
    let op = rig.op().unwrap();
    rig.answer(&op, ContactResult::Done);
    assert_eq!(marked(&mut rig), Value::Null);
}

#[derive(Clone, Debug)]
enum Step {
    /// The owner adds an address, takes the nth away, puts it first, or writes a note.
    Add,
    Remove(usize),
    First(usize),
    Note,
    /// The server lets the nth address go, or is given one by another device.
    DropThere(usize),
    AddThere,
    /// The queue is full, or has room; the folder may only be read, or be changed.
    Full(bool),
    Shut(bool),
    Read(bool),
    Send(ContactResult),
    Restart,
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let answer = prop_oneof![
        3 => Just(ContactResult::Done),
        2 => Just(ContactResult::Refused),
        1 => Just(ContactResult::Denied),
        1 => Just(ContactResult::Failed),
    ];
    let step = prop_oneof![
        3 => Just(Step::Add),
        1 => (0usize..6).prop_map(Step::Remove),
        1 => (0usize..6).prop_map(Step::First),
        1 => Just(Step::Note),
        3 => (0usize..3).prop_map(Step::DropThere),
        1 => Just(Step::AddThere),
        2 => any::<bool>().prop_map(Step::Full),
        1 => any::<bool>().prop_map(Step::Shut),
        5 => any::<bool>().prop_map(Step::Read),
        4 => answer.prop_map(Step::Send),
        1 => Just(Step::Restart),
    ];
    prop::collection::vec(step, 1..40)
}

/// Plays `steps` and checks after each that:
/// - an address goes from here only when the owner takes it away, the server deleted it, or the
///   server refused the very edit that added it, and that is said;
/// - one the server deleted, and that a read took in with no edit of the owner's to the addresses
///   waiting, never goes up again;
/// - the addresses are sent only when the owner changed them or one waits, and the notes only
///   when the owner changed those.
///
/// And that once nothing is in the way the server has the addresses it has places for.
fn play(ews: bool, steps: &[Step]) {
    let mut rig = Rig::new(ews, &["s1@example.org", "s2@example.org", "s3@example.org"], &[]);
    let mut next = 0u32;
    let mut fresh = |who: &str| {
        next += 1;
        format!("{who}{next}@example.org")
    };
    // Added by the owner and not taken by the server yet; let go by the server; and of those the
    // ones a read took in.
    let (mut unsent, mut let_go, mut dead) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    // Let go while the owner's own change of the list, with them in it, waited: a list the owner
    // changed wins as a whole (field by field), so these are the owner's, written again.
    let mut rewritten: BTreeSet<String> = BTreeSet::new();
    // The owner changed the addresses, or the notes, and the server hasn't answered that yet.
    let (mut edited, mut noted, mut refusals) = (false, false, false);
    for (n, step) in steps.iter().enumerate() {
        let at = format!("step {n}, {step:?} of {steps:?}");
        let before = rig.emails_here();
        let (mut taken_away, mut told) = (None, false);
        let send = |list: &[String]| json!({"emails": list.iter().map(|e| json!({"label": "", "value": e})).collect::<Vec<_>>()});
        match step {
            Step::Add => {
                let new = fresh("o");
                if rig.edit(send(&[before.clone(), vec![new.clone()]].concat())) {
                    unsent.insert(new);
                    edited = true;
                }
            }
            Step::Remove(at) if *at < before.len() && before.len() > 1 => {
                let mut list = before.clone();
                let gone = list.remove(*at);
                if rig.edit(send(&list)) {
                    (taken_away, edited) = (Some(gone), true);
                }
            }
            Step::First(at) if *at < before.len() => {
                let mut list = before.clone();
                let first = list.remove(*at);
                list.insert(0, first);
                edited |= rig.edit(send(&list));
            }
            Step::Note => noted |= rig.edit(json!({"notes": fresh("note")})),
            Step::DropThere(at) if *at < rig.emails.len() => {
                let gone = rig.emails[*at].value.clone();
                rig.change_there(|rig| {
                    rig.emails.remove(*at);
                });
                let_go.insert(gone);
            }
            Step::AddThere if rig.emails.len() < 3 => {
                let new = fresh("t");
                rig.change_there(|rig| rig.emails.push(Labeled::new("", new)));
            }
            Step::Full(full) => rig.fill(*full),
            Step::Shut(shut) => rig.writable = !shut,
            Step::Read(whole) => {
                let seen = *whole || rig.changed;
                rig.read(*whole);
                let gone = let_go.iter().filter(|e| seen && !Rig::values(&rig.emails).contains(e));
                if edited {
                    let here = rig.emails_here();
                    rewritten.extend(gone.filter(|e| here.contains(e)).cloned());
                } else {
                    dead.extend(gone.filter(|e| !rewritten.contains(*e)).cloned());
                }
            }
            Step::Send(result) => {
                if let Some(op) = rig.op() {
                    let (there, sent) = (Rig::values(&rig.emails), Rig::values(&op.values.emails));
                    let places = Rig::values(&rig.placed(&op.values.emails));
                    if op.fields.contains(&ContactField::Emails) {
                        assert!(sent.iter().all(|e| !dead.contains(e)), "{at}: sent back {sent:?}, deleted there {dead:?}");
                        assert!(edited || places.iter().any(|e| !there.contains(e)), "{at}: {sent:?} sent for nothing");
                    }
                    assert!(noted || !op.fields.contains(&ContactField::Notes), "{at}: a note the owner didn't change");
                    told = !rig.answer(&op, *result).is_empty();
                    let open = rig.s.mailbox.contact_changes.iter().any(|c| c.contact == rig.bo && !c.fields.is_empty() && c.attempts > 0);
                    if !open {
                        refusals |= told;
                        (edited, noted) = (false, false);
                        if !told {
                            unsent.clear();
                        }
                    }
                }
            }
            Step::Restart => {
                let file = serde_json::to_string(&rig.s.mailbox).unwrap();
                rig.s = Session::at(serde_json::from_str::<Mailbox>(&file).unwrap(), NOW, 0);
            }
            _ => {}
        }
        let after = rig.emails_here();
        for lost in before.iter().filter(|e| !after.contains(e)) {
            let by_server = matches!(step, Step::Read(_)) && let_go.contains(lost);
            let refused = told && (unsent.contains(lost) || let_go.contains(lost));
            assert!(taken_away.as_ref() == Some(lost) || by_server || refused, "{at}: {lost} is lost: {before:?} -> {after:?}");
        }
    }
    // Nothing in the way any more. (What was refused is tried again once the contact changed.)
    rig.fill(false);
    rig.writable = true;
    if refusals {
        rig.change_there(|_| {});
    }
    for _ in 0..3 {
        rig.read(false);
        if let Some(op) = rig.op() {
            rig.answer(&op, ContactResult::Done);
        }
    }
    rig.read(true);
    let here = rig.s.mailbox.contact(rig.bo).unwrap().emails.clone();
    let sorted = |list: &[Labeled]| Rig::values(list).into_iter().collect::<BTreeSet<_>>();
    assert_eq!(sorted(&rig.placed(&here)), sorted(&rig.emails), "in the end, after {steps:?}");
    assert!(rig.op().is_none(), "nothing left to send after {steps:?}");
}

proptest! {
    #[test]
    fn no_waiting_address_is_lost_and_no_deleted_one_sent_back(ews in any::<bool>(), steps in steps()) {
        play(ews, &steps);
    }
}
