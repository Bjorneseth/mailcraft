// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! A message of an Exchange server account that is larger than MailCraft takes (#3129): it stays
//! as its headers, says so, is told of once, and is never asked for again.

use mailcraft_model::Message;
use mailcraft_model::sync::{EwsFolderDeltas, EwsMessagePage, GraphFetched, GraphFolder, GraphMessage, ServerMessage};
use serde_json::json;

use super::*;

const ME: &str = "ada@example.org";
const URL: &str = "https://exchange.example.org/EWS/Exchange.asmx";

fn piece(account: Id) -> EwsMailResult {
    EwsMailResult { account, email: ME.into(), url: URL.into(), partial: true, ..Default::default() }
}

fn listed(id: &str, key: &str, draft: bool) -> GraphMessage {
    GraphMessage {
        server: ServerMessage { id: id.into(), size: 60 << 20, change_key: key.into(), ..Default::default() },
        subject: format!("About {id}"),
        received: 1_000,
        preview: "Attached are the drawings".into(),
        draft: Some(draft),
        ..Default::default()
    }
}

/// An account with "Drawings" (`big`) and "Kickoff" (`small`) listed in its Inbox, and a draft
/// (`draft`), keeping all its mail.
fn session() -> (Session, Id) {
    let mut s = Session::empty();
    let added = s.run("account.add", &json!({"email": ME, "kind": "exchange", "ews": {"url": URL}})).unwrap();
    let account = added["id"].as_u64().unwrap();
    s.run("account.edit", &json!({"id": account, "keepOffline": "all", "downloadInFull": "everything"})).unwrap();
    let folder = |id: &str, name: &str, kind| GraphFolder { id: id.into(), name: name.into(), kind, ..Default::default() };
    let changed = vec![folder("F1", "Inbox", FolderKind::Inbox), folder("F2", "Drafts", FolderKind::Drafts)];
    let folders = Some(EwsFolderDeltas { changed, afresh: true, ..Default::default() });
    apply_ews_mail(&mut s, EwsMailResult { folders, hierarchy: "H1".into(), ..piece(account) }).unwrap();
    page(&mut s, account, "F1", "", "S1", vec![listed("big", "K1", false), listed("small", "K1", false)]);
    page(&mut s, account, "F2", "", "D1", vec![listed("draft", "K1", true)]);
    (s, account)
}

fn page(s: &mut Session, account: Id, folder: &str, from: &str, state: &str, messages: Vec<GraphMessage>) {
    let page = EwsMessagePage {
        folder: folder.into(),
        messages,
        afresh: from.is_empty(),
        last: true,
        from: from.into(),
        state: state.into(),
        ..Default::default()
    };
    apply_ews_mail(s, EwsMailResult { pages: vec![page], ..piece(account) }).unwrap();
}

fn here<'s>(s: &'s Session, id: &str) -> &'s Message {
    s.mailbox.messages.values().find(|m| m.server.as_ref().is_some_and(|server| server.id == id)).unwrap()
}

fn too_large(account: Id, ids: &[&str]) -> GraphFetchResult {
    let ids: Vec<String> = ids.iter().map(|id| (*id).to_owned()).collect();
    GraphFetchResult { account, email: ME.into(), failed: ids.clone(), too_large: ids, ..Default::default() }
}

fn queue(s: &Session, account: Id) -> Vec<String> {
    let mut ids = ews_fetch_request(s, account, None, 100).unwrap().ids;
    ids.sort();
    ids
}

/// The mailbox saved and opened again: what this session alone remembered is gone.
fn opened_again(s: &Session) -> Session {
    let mut again = Session::empty();
    again.mailbox = serde_json::from_value(serde_json::to_value(&s.mailbox).unwrap()).unwrap();
    again
}

/// Before, it was asked for again at every start, and each time its reading pane showed it.
#[test]
fn a_message_too_large_is_asked_for_once_and_not_again_after_a_restart() {
    let (mut s, account) = session();
    assert_eq!(queue(&s, account), ["big", "draft", "small"]);
    apply_ews_fetch(&mut s, too_large(account, &["big"])).unwrap();
    assert_eq!(queue(&s, account), ["draft", "small"]);
    let again = opened_again(&s);
    assert_eq!(queue(&again, account), ["draft", "small"], "it is not asked for at every start");
    let big = here(&again, "big");
    assert!(ews_fetch_request(&again, account, Some(big.id), 1).unwrap().ids.is_empty(), "nor when it is opened");
    assert!(!again.mailbox.fetchable(big));
    // It is still only its headers, on the server, and known to be: nothing takes it for whole.
    assert!(big.unfetched && big.not_downloaded > 50 << 20 && big.partly_here());
    assert_eq!((big.subject.as_str(), big.body.text.as_str()), ("About big", "Attached are the drawings"));
}

#[test]
fn the_owner_is_told_once_which_message_is_too_large() {
    let (mut s, account) = session();
    let said = apply_ews_fetch(&mut s, too_large(account, &["big"])).unwrap();
    let lines: Vec<&str> = said["tooLarge"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains("About big") && lines[0].contains("50.0 MB"), "{lines:?}");
    // Said again by a host, it is no news.
    let said = apply_ews_fetch(&mut s, too_large(account, &["big"])).unwrap();
    assert_eq!(said["tooLarge"], json!([]));
}

/// A host's word is held to what is asked: an id that is none, or of a message that is here whole,
/// marks nothing; and one that came larger than is kept is as one the host said was.
#[test]
fn only_a_message_still_to_come_is_marked() {
    let (mut s, account) = session();
    let mime = b"From: zoe@example.org\r\nSubject: Kickoff\r\n\r\nThe whole text.\r\n".to_vec();
    let fetched = vec![GraphFetched { id: "small".into(), mime }];
    apply_ews_fetch(&mut s, GraphFetchResult { fetched, ..too_large(account, &["small", "nobody", "b\u{1}d"]) }).unwrap();
    assert!(!here(&s, "small").unfetched && here(&s, "small").not_downloaded == 0);
    let fetched = vec![GraphFetched { id: "big".into(), mime: vec![b'x'; (50 << 20) + 1] }];
    let said = apply_ews_fetch(&mut s, GraphFetchResult { fetched, ..too_large(account, &[]) }).unwrap();
    assert_eq!(said["tooLarge"].as_array().unwrap().len(), 1);
    assert!(here(&s, "big").not_downloaded > 0);
}

/// It can't be moved to another account, whose copy would be the headers alone, nor forwarded as
/// a file; and a draft made smaller elsewhere is fetched again.
#[test]
fn a_message_too_large_stays_where_it_is_and_a_draft_changed_there_is_fetched_again() {
    let (mut s, account) = session();
    apply_ews_fetch(&mut s, too_large(account, &["big", "draft"])).unwrap();
    let big = here(&s, "big").id;
    let why = s.run("mail.forwardAsAttachment", &json!({"ids": [big]})).unwrap_err().to_string();
    assert!(why.contains("too large to download"), "{why}");
    let local = s.run("account.add", &json!({"email": "zoe@example.org", "kind": "local"})).unwrap()["id"].as_u64().unwrap();
    let to = s.mailbox.folders.iter().find(|f| f.account == local).unwrap().id;
    let _ = s.run("mail.move", &json!({"ids": [big], "folder": to}));
    let big = here_or_moving(&s, big);
    assert!(big.unfetched && big.not_downloaded > 0, "never taken for whole, so its original is never let go");
    page(&mut s, account, "F2", "D1", "D2", vec![listed("draft", "K2", true)]);
    assert_eq!(here(&s, "draft").not_downloaded, 0);
    assert!(opened_again(&s).mailbox.fetchable(here(&s, "draft")));
}

fn here_or_moving(s: &Session, id: Id) -> &Message {
    s.mailbox.message(id).unwrap()
}
