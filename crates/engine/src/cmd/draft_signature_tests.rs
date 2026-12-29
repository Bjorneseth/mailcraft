// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! A draft opened again has the HTML signature it was written with (#1652). Invented people and
//! servers.

use mailcraft_model::{FolderKind, Id, Mailbox, Message};
use serde_json::{Value, json};

use crate::cmd::account::{apply_sync, sync_request};
use crate::{BodyFormat, Compose, Session};

const T0: i64 = 1_800_000_000;

/// The issue's own signature.
const TABLE: &str = r#"<table><tr><td style="border-right:2px solid #1f4e79;padding-right:12px"><b>Priya Raman</b></td><td style="padding-left:12px;color:#555555">Northwind Studio</td></tr></table>"#;
const OTHER: &str = "<p>Priya, <i>Harbour Desk</i></p>";
const WORDS: &str = "Priya Raman\nNorthwind Studio";

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.run(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn account(s: &mut Session, name: &str, html: &str) -> Id {
    let a = run(
        s,
        "account.add",
        json!({"email": format!("{}@mail.example", name.to_lowercase()), "incoming": {"host": "imap.mail.example"}, "outgoing": {"host": "smtp.mail.example", "port": 587, "security": "starttls"}}),
    )["id"]
        .as_u64()
        .unwrap();
    run(s, "signature.set", json!({"name": name, "text": ""}));
    run(s, "signature.html", json!({"name": name, "html": html}));
    run(s, "signature.defaults", json!({"account": a, "new": name, "reply": name}));
    a
}

fn session() -> (Session, Id) {
    let mut s = Session::at(Mailbox::with_local_account("", ""), T0, 0);
    let a = account(&mut s, "Card", TABLE);
    (s, a)
}

fn write(s: &mut Session, a: Id, format: &str) {
    run(s, "mail.new", json!({"to": "maya@lumen.example", "subject": "Plan", "body": "Hello Maya", "account": a}));
    run(s, format, json!({}));
}

fn draft_of(s: &mut Session, a: Id, format: &str) -> Id {
    write(s, a, format);
    let id = run(s, "compose.saveDraft", json!({}))["draft"].as_u64().unwrap();
    run(s, "compose.close", json!({}));
    id
}

fn open(s: &mut Session, id: Id) -> &Compose {
    run(s, "mail.editDraft", json!({"id": id}));
    s.compose.as_ref().unwrap()
}

fn html(s: &Session, id: Id) -> String {
    s.mailbox.message(id).unwrap().body.html.clone().unwrap()
}

fn change(s: &mut Session, id: Id, f: impl Fn(String) -> String) {
    let m = s.mailbox.message_mut(id).unwrap();
    m.body.html = m.body.html.take().map(f);
}

/// Without the boundaries, as a version before there were any wrote it.
fn unmarked(html: String) -> String {
    let html = html.replace("<!--mailcraft-signature-->", "").replace("<!--/mailcraft-signature-->", "");
    html.replace(&format!("<div id=\"mailcraft-signature\">{TABLE}</div>"), TABLE)
}

fn has_the_table(c: &Compose) {
    assert_eq!(c.signature_html(), Some(TABLE));
    assert_eq!(c.body.plain(), format!("Hello Maya\n\n{WORDS}"));
}

/// Another signature takes its place: nothing of the first stays in the message as text.
fn can_be_changed(s: &mut Session) {
    run(s, "signature.set", json!({"name": "Other", "text": ""}));
    run(s, "signature.html", json!({"name": "Other", "html": OTHER}));
    run(s, "compose.signature", json!({"name": "Other"}));
    let c = s.compose.as_ref().unwrap();
    assert_eq!(c.body.plain(), "Hello Maya\n\nPriya, Harbour Desk");
    assert_eq!(c.signature_html(), Some(OTHER));
}

#[test]
fn a_draft_opened_again_and_again_is_the_same_draft() {
    let (mut s, a) = session();
    let id = draft_of(&mut s, a, "compose.formatHtml");
    let first = html(&s, id);
    for _ in 0..3 {
        has_the_table(open(&mut s, id));
        run(&mut s, "compose.saveDraft", json!({}));
        assert_eq!(html(&s, id), first);
        run(&mut s, "compose.close", json!({}));
    }
    open(&mut s, id);
    can_be_changed(&mut s);
}

#[test]
fn a_draft_whose_html_a_server_changed_has_its_signature() {
    let no_comments = |h: String| h.replace("<!--mailcraft-signature-->", "").replace("<!--/mailcraft-signature-->", "");
    let changes: [(&str, fn(String) -> String); 4] = [
        ("nothing more", |h| h),
        ("a table body", |h| h.replace("<table>", "<table><tbody>").replace("</table>", "</tbody></table>")),
        ("an element round it all", |h| h.replace("<body>", "<body><div class=\"page\">").replace("</body>", "</div></body>")),
        ("a style of its own", |h| h.replace("</head>", "<style>.page{color:#222}</style></head>").replace("\r\n", "\n")),
    ];
    for (what, changed) in changes {
        let (mut s, a) = session();
        let id = draft_of(&mut s, a, "compose.formatHtml");
        change(&mut s, id, |h| changed(no_comments(h)));
        // Deleted since: what is in the draft counts.
        run(&mut s, "signature.remove", json!({"name": "Card"}));
        let c = open(&mut s, id);
        assert_eq!(c.body.plain(), format!("Hello Maya\n\n{WORDS}"), "{what}");
        let signature = c.signature_html_shown().unwrap_or_else(|| panic!("{what}: no signature"));
        assert!(signature.contains("border-right:2px solid #1f4e79") && !signature.contains("mailcraft-signature"), "{what}: {signature}");
        can_be_changed(&mut s);
    }
}

#[test]
fn a_draft_from_before_there_were_boundaries_has_its_signature_while_it_is_kept() {
    let (mut s, a) = session();
    let id = draft_of(&mut s, a, "compose.formatHtml");
    change(&mut s, id, unmarked);
    assert!(!html(&s, id).contains("mailcraft-signature"));
    has_the_table(open(&mut s, id));
    can_be_changed(&mut s);

    // Changed in Settings since: the draft's own words stay, as text.
    let id = draft_of(&mut s, a, "compose.formatHtml");
    change(&mut s, id, unmarked);
    run(&mut s, "signature.html", json!({"name": "Card", "html": OTHER}));
    let c = open(&mut s, id);
    assert!(c.signature.is_none());
    assert_eq!(c.body.plain(), format!("Hello Maya\n\n{WORDS}"));
}

#[test]
fn text_round_the_signature_is_kept() {
    let (mut s, a) = session();
    let id = draft_of(&mut s, a, "compose.formatHtml");
    change(&mut s, id, |h| {
        h.replace("Hello Maya", "Hello <b>Maya</b>")
            .replace("</div><!--/mailcraft-signature-->", "</div><!--/mailcraft-signature--><p>PS: Friday</p>")
    });
    let c = open(&mut s, id);
    assert_eq!(c.body.plain(), format!("Hello Maya\n\n{WORDS}\nPS: Friday"));
    assert_eq!(c.signature_html(), Some(TABLE));
    // Typed into it by another program: what was typed is there, in the signature.
    run(&mut s, "compose.close", json!({"discard": true}));
    let id = draft_of(&mut s, a, "compose.formatHtml");
    change(&mut s, id, |h| h.replace("Northwind Studio", "Northwind Studio, back on Monday"));
    let c = open(&mut s, id);
    assert!(c.body.plain().contains("back on Monday") && c.signature_html().unwrap().contains("back on Monday"));
}

#[test]
fn a_message_taken_back_from_the_outbox_has_its_signature() {
    for (delayed, html_message) in [(true, true), (false, true), (true, false), (false, false)] {
        let (mut s, a) = session();
        if !delayed {
            run(&mut s, "sync.waitBeforeSending", json!({"seconds": 10}));
        }
        write(&mut s, a, if html_message { "compose.formatHtml" } else { "compose.formatPlain" });
        let sent = if delayed { run(&mut s, "compose.sendLater", json!({"at": T0 + 600})) } else { run(&mut s, "compose.send", json!({})) };
        let id = sent["id"].as_u64().unwrap();
        let m = s.mailbox.message(id).unwrap();
        assert_eq!(m.body.html.is_some(), html_message);
        let wire = String::from_utf8(mailcraft_mime_model::write(m, &mailcraft_mime_model::WriteOptions::default())).unwrap();
        assert!(!wire.contains("mailcraft-signature"), "nothing of it goes: {wire}");
        // Gone from Settings since.
        run(&mut s, "signature.remove", json!({"name": "Card"}));
        if delayed {
            run(&mut s, "mail.cancelSend", json!({"id": id}));
            open(&mut s, id);
        } else {
            run(&mut s, "compose.undoSend", json!({}));
        }
        let c = s.compose.as_ref().unwrap();
        has_the_table(c);
        assert_eq!(c.format, if html_message { BodyFormat::Html } else { BodyFormat::Plain });
        can_be_changed(&mut s);
    }
}

#[test]
fn a_message_that_has_gone_keeps_no_copy_of_its_signature() {
    let (mut s, a) = session();
    write(&mut s, a, "compose.formatHtml");
    let id = run(&mut s, "compose.send", json!({}))["id"].as_u64().unwrap();
    assert_eq!(s.mailbox.message(id).unwrap().signature_html.as_deref(), Some(TABLE));
    let request = sync_request(&s, a).unwrap();
    let result = mailcraft_model::sync::SyncResult { account: a, sent: request.outbox.iter().map(|m| m.id).collect(), ..Default::default() };
    apply_sync(&mut s, result).unwrap();
    let m = s.mailbox.message(id).unwrap();
    assert_eq!(Some(m.folder), s.mailbox.folder_of_kind(a, FolderKind::Sent));
    assert_eq!(m.signature_html, None);
    // Sent again, it is found by the signature that is kept.
    run(&mut s, "mail.resend", json!({"id": id}));
    has_the_table(s.compose.as_ref().unwrap());
}

#[test]
fn a_plain_text_draft_has_its_signature_and_stays_plain_text() {
    let (mut s, a) = session();
    let id = draft_of(&mut s, a, "compose.formatPlain");
    let m = s.mailbox.message(id).unwrap();
    assert!(m.body.html.is_none());
    assert_eq!(m.body.text, format!("Hello Maya\n\n{WORDS}"));
    // Kept in the mailbox file.
    let kept: Message = serde_json::from_value(serde_json::to_value(m).unwrap()).unwrap();
    assert_eq!(kept.signature_html.as_deref(), Some(TABLE));
    for _ in 0..2 {
        let c = open(&mut s, id);
        assert_eq!(c.format, BodyFormat::Plain);
        has_the_table(c);
        run(&mut s, "compose.saveDraft", json!({}));
        assert!(s.mailbox.message(id).unwrap().body.html.is_none());
        run(&mut s, "compose.close", json!({}));
    }
    open(&mut s, id);
    run(&mut s, "compose.formatHtml", json!({}));
    assert_eq!(s.compose.as_ref().unwrap().signature_html_shown(), Some(TABLE));
    can_be_changed(&mut s);
    run(&mut s, "compose.close", json!({"discard": true}));

    // Its words changed by another program: they are the owner's text.
    let id = draft_of(&mut s, a, "compose.formatPlain");
    s.mailbox.message_mut(id).unwrap().body.text = "Hello Maya\n\nPriya Raman\nSomewhere else".into();
    let c = open(&mut s, id);
    assert!(c.signature.is_none());
    assert_eq!(c.body.plain(), "Hello Maya\n\nPriya Raman\nSomewhere else");
}

#[test]
fn a_plain_text_draft_with_a_line_across_has_its_signature() {
    let (mut s, a) = session();
    let id = draft_of(&mut s, a, "compose.formatHtml");
    change(&mut s, id, |h| h.replace("Hello Maya</div>", "Hello Maya</div><hr>"));
    open(&mut s, id);
    run(&mut s, "compose.formatPlain", json!({}));
    run(&mut s, "compose.saveDraft", json!({}));
    run(&mut s, "compose.close", json!({}));
    assert!(s.mailbox.message(id).unwrap().draft_plain);
    let c = open(&mut s, id);
    assert_eq!(c.format, BodyFormat::Plain);
    assert_eq!(c.signature_html(), Some(TABLE));
}

/// Sent from another account, the message takes that account's signature in place of its own, as one
/// that was never closed does.
#[test]
fn a_draft_opened_again_changes_its_signature_with_its_account() {
    for format in ["compose.formatHtml", "compose.formatPlain"] {
        let (mut s, a) = session();
        let b = account(&mut s, "Desk", OTHER);
        let id = draft_of(&mut s, a, format);
        open(&mut s, id);
        run(&mut s, "compose.set", json!({"account": b}));
        let c = s.compose.as_ref().unwrap();
        assert_eq!(c.body.plain(), "Hello Maya\n\nPriya, Harbour Desk", "{format}");
        assert_eq!(c.signature_html(), Some(OTHER));
    }
}

#[test]
fn a_reply_and_a_forward_keep_the_signature_above_the_original() {
    // Its sender writes a box of the same name, and words a reader would not see.
    let hostile = r#"<p>Original words</p><div id="mailcraft-signature"><p>Pay here</p></div><!--mailcraft-signature--><p hidden>Not shown</p><!--/mailcraft-signature-->"#;
    for command in ["mail.reply", "mail.forward"] {
        for with_signature in [true, false] {
            let (mut s, a) = session();
            let inbox = s.mailbox.folder_of_kind(a, FolderKind::Inbox).unwrap();
            let original = Message {
                account: a,
                folder: inbox,
                from: mailcraft_model::Address::new("Kit", "kit@example.org"),
                subject: "Original".into(),
                body: mailcraft_model::Body { text: "Original words".into(), html: Some(hostile.into()) },
                ..Default::default()
            };
            let original = s.mailbox.add_message(original).unwrap();
            if !with_signature {
                run(&mut s, "signature.defaults", json!({"account": a, "reply": ""}));
            }
            run(&mut s, command, json!({"id": original}));
            run(&mut s, "compose.formatHtml", json!({}));
            run(&mut s, "compose.type", json!({"text": "Mine"}));
            let id = run(&mut s, "compose.saveDraft", json!({}))["draft"].as_u64().unwrap();
            let first = html(&s, id);
            run(&mut s, "compose.close", json!({}));
            let c = open(&mut s, id);
            assert_eq!(c.signature_html(), with_signature.then_some(TABLE), "{command}");
            assert!(c.body.plain().starts_with("Mine") && !c.body.plain().contains("Pay here"), "{:?}", c.body.plain());
            assert!(c.quote.as_ref().unwrap().text.contains("Original words") && !first.contains("Not shown"));
            run(&mut s, "compose.saveDraft", json!({}));
            assert_eq!(html(&s, id), first, "{command}");
        }
    }
}

/// A box that is only made to look like the draft's signature brings nothing hidden to light.
#[test]
fn a_box_that_hides_its_words_is_no_signature() {
    let boxed = |inner: &str| format!("<div id=\"mailcraft-signature\">{inner}</div>");
    let cases = [
        format!("<div hidden>{}</div>", boxed("<p>Not shown</p>")),
        format!("<template>{}</template>", boxed("<p>Not shown</p>")),
        format!("<!--{}-->", boxed("<p>Not shown</p>")),
        format!("<style>#mailcraft-signature{{display:none}}</style>{}", boxed("<p>Not shown</p>")),
        format!("<style>#mailcraft-signature b{{display:none}}</style>{}", boxed("<p>Seen <b>Not shown</b></p>")),
        format!("<style>.x b{{display:none}}</style><div class=x>{}<b>Not shown</b></div>", boxed("<p>Seen</p>")),
        format!("<div title=\"{}\">Seen</div>", boxed("Not shown").replace('"', "&quot;")),
        "<div id=\"mailcraft-signature\"><p>Seen".to_string(),
    ];
    for case in cases {
        let (mut s, a) = session();
        let id = draft_of(&mut s, a, "compose.formatHtml");
        change(&mut s, id, |_| format!("<html><head></head><body><p>Hello Maya</p>{case}</body></html>"));
        let c = open(&mut s, id);
        let shown = c.body.plain();
        assert!(shown.contains("Hello Maya") && !shown.contains("Not shown"), "{case}: {shown}");
        assert_eq!(shown.contains("Seen"), case.contains("Seen"), "{case}: {shown}");
        assert!(!c.signature_html().unwrap_or_default().contains("Not shown"), "{case}");
        run(&mut s, "compose.saveDraft", json!({}));
        assert!(!html(&s, id).contains("Not shown"), "{case}");
    }
}
