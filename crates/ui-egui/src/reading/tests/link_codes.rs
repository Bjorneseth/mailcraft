// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tracking codes come off a link from somebody else when it is opened or its address copied,
//! and nowhere else (#3492).
//!
//! The people and hosts are invented.

use egui_kittest::kittest::Queryable;
use mailcraft_engine::agent::{Class, Verdict};
use mailcraft_model::Body;

use super::*;

const WRITTEN: &str = "https://shop.example/offer?id=7&utm_source=letter&fbclid=abc";
const CLEAN: &str = "https://shop.example/offer?id=7";
const LIST: &str = "https://news.example/u/7f3a?utm_source=letter";

/// A window with one message that links to [`WRITTEN`] and to its list's [`LIST`].
fn app() -> (MailApp, u64) {
    let mut mailbox = Mailbox::with_local_account("Avery Quinn", "avery@lumen-works.example");
    served_by_example_org(&mut mailbox);
    let inbox = mailbox.inbox().unwrap();
    let id = mailbox
        .add_message(Message {
            folder: inbox,
            subject: "Offer".into(),
            date: NOW - 3_600,
            // As mail from a list that passed the server's checks, so that Unsubscribe is offered.
            from: Address::new("Lumen Shop", "offers@news.example"),
            uid: 1,
            hops_kept: true,
            headers: vec![
                ("Authentication-Results".into(), "mx.example.org; dkim=pass header.d=news.example; dmarc=pass header.from=news.example".into()),
                ("List-Unsubscribe".into(), format!("<{LIST}>")),
                ("Received".into(), "from mail.news.example by mx.example.org with ESMTPS id 1".into()),
            ],
            body: Body {
                html: Some(format!(
                    "<p><a href=\"{}\">See the offer</a></p><p><a href=\"{LIST}\">Leave the list</a></p>",
                    WRITTEN.replace('&', "&amp;")
                )),
                ..Body::default()
            },
            ..Message::default()
        })
        .unwrap();
    let mut app = MailApp::new(Session::at(mailbox, NOW, 0), Services::default());
    app.autosave = false;
    app.session.driver.set_auto_sync(false);
    (app, id)
}

fn urls(commands: &[egui::OutputCommand]) -> Vec<String> {
    commands.iter().filter_map(|c| if let egui::OutputCommand::OpenUrl(open) = c { Some(open.url.clone()) } else { None }).collect()
}

/// A press and its release where `at` is, and what that asked to be opened.
fn click(harness: &mut Window, at: egui::Pos2) -> Vec<String> {
    harness.event(egui::Event::PointerMoved(at));
    harness.run_steps(2);
    let mut asked = Vec::new();
    for pressed in [true, false] {
        harness.event(button(at, egui::PointerButton::Primary, pressed, egui::Modifiers::NONE));
        harness.step();
        asked.extend(urls(&harness.output().platform_output.commands));
    }
    harness.run_steps(2);
    asked
}

fn right_click(harness: &mut Window, at: egui::Pos2) {
    harness.event(egui::Event::PointerMoved(at));
    harness.run_steps(2);
    for pressed in [true, false] {
        harness.event(button(at, egui::PointerButton::Secondary, pressed, egui::Modifiers::NONE));
        harness.step();
    }
    harness.run_steps(2);
}

/// What choosing the menu's `item` asks of the system: what is opened and what is copied.
fn choose(harness: &mut Window, item: &str) -> (Vec<String>, Option<String>) {
    let at = harness.get_by_label(item).rect().center();
    harness.event(egui::Event::PointerMoved(at));
    harness.run_steps(2);
    let (mut opened, mut copied) = (Vec::new(), None);
    for n in 0..4 {
        if n < 2 {
            harness.event(button(at, egui::PointerButton::Primary, n == 0, egui::Modifiers::NONE));
        }
        harness.step();
        opened.extend(urls(&harness.output().platform_output.commands));
        copied = copied.or_else(|| clipboard(harness));
    }
    (opened, copied)
}

fn on(harness: &Window, id: u64, words: &str) -> egui::Pos2 {
    gap(harness, id, words, 2) + egui::vec2(1.0, 0.0)
}

fn copy_address(harness: &mut Window, params: serde_json::Value) -> String {
    harness.state_mut().execute("ui.copyLinkAddress", params).unwrap();
    copied_within(harness, 3).unwrap()
}

#[test]
fn a_click_and_a_copy_give_the_address_without_its_codes_and_the_message_keeps_them() {
    let (app, id) = app();
    let before = app.session.mailbox.message(id).unwrap().body.clone();
    let mut harness = window(app, (1280.0, 900.0));
    select(&mut harness, id);
    let at = on(&harness, id, "See the offer");
    assert_eq!(click(&mut harness, at), [CLEAN]);
    // The tip shows what opens, and says that codes came off.
    harness.event(egui::Event::PointerMoved(at));
    harness.run_steps(4);
    assert!(says(&harness, "Tracking codes removed"));
    assert!(says(&harness, CLEAN) && !says(&harness, "utm_source"));
    assert_eq!(copy_address(&mut harness, json!({"url": WRITTEN})), CLEAN);
    assert_eq!(copy_address(&mut harness, json!({"url": WRITTEN, "original": true})), WRITTEN);
    assert_eq!(harness.state().session.mailbox.message(id).unwrap().body, before);
}

#[test]
fn the_menu_opens_and_copies_the_original() {
    let (app, id) = app();
    let mut harness = window(app, (1280.0, 900.0));
    select(&mut harness, id);
    let at = on(&harness, id, "See the offer");
    for (item, opened, copied) in [
        ("Copy Link Address", vec![], Some(CLEAN)),
        ("Open Original Link", vec![WRITTEN.to_string()], None),
        ("Copy Original Link", vec![], Some(WRITTEN)),
    ] {
        right_click(&mut harness, at);
        assert_eq!(choose(&mut harness, item), (opened, copied.map(str::to_string)), "{item}");
    }
}

#[test]
fn with_the_setting_off_every_way_gives_the_link_as_written() {
    let (mut app, id) = app();
    assert!(app.ui.remove_tracking_codes, "on unless the owner turns it off");
    assert_eq!(app.execute("ui.removeTrackingCodes", json!({})).unwrap(), json!({"value": false}));
    let mut harness = window(app, (1280.0, 900.0));
    select(&mut harness, id);
    let at = on(&harness, id, "See the offer");
    assert_eq!(click(&mut harness, at), [WRITTEN]);
    assert_eq!(copy_address(&mut harness, json!({"url": WRITTEN})), WRITTEN);
    right_click(&mut harness, at);
    assert!(harness.query_by_label("Copy Link Address").is_some());
    assert!(harness.query_by_label("Open Original Link").is_none() && harness.query_by_label("Copy Original Link").is_none());
}

#[test]
fn the_senders_unsubscribe_address_is_never_touched() {
    let (app, id) = app();
    let mut harness = window(app, (1280.0, 900.0));
    select(&mut harness, id);
    let at = on(&harness, id, "Leave the list");
    assert_eq!(click(&mut harness, at), [LIST]);
    assert_eq!(copy_address(&mut harness, json!({"url": LIST})), LIST);
    right_click(&mut harness, at);
    assert!(harness.query_by_label("Open Original Link").is_none());
    // Nor by Unsubscribe itself, which opens the sender's page as it is.
    harness.state_mut().execute("ui.unsubscribe", json!({"message": id})).unwrap();
    harness.step();
    assert_eq!(urls(&harness.output().platform_output.commands), [LIST]);
}

#[test]
fn a_message_window_and_the_original_under_a_reply_take_codes_off_too() {
    let (app, id) = app();
    let mut harness = window(app, (1280.0, 900.0));
    select(&mut harness, id);
    let window_id = harness.state_mut().execute("ui.openWindow", json!({"message": id})).unwrap()["window"].as_u64().unwrap();
    harness.run_steps(6);
    let place = Place::Window(window_id);
    assert!(super::super::view::kept_at(&harness.ctx, place, id, |_, _| ()).is_some());
    assert_eq!(copy_address(&mut harness, json!({"url": WRITTEN, "window": window_id})), CLEAN);
    assert_eq!(copy_address(&mut harness, json!({"url": LIST, "window": window_id})), LIST);
    harness.state_mut().execute("ui.closeWindow", json!({"all": true})).unwrap();
    harness.state_mut().execute("mail.reply", json!({"id": id})).unwrap();
    harness.run_steps(6);
    assert!(super::super::view::kept_at(&harness.ctx, Place::Quote, id, |_, _| ()).is_some());
    assert_eq!(copy_address(&mut harness, json!({"url": WRITTEN, "quote": true})), CLEAN);
    assert_eq!(copy_address(&mut harness, json!({"url": LIST, "quote": true})), LIST);
}

#[test]
fn a_link_of_the_original_made_text_opens_cleaned_and_the_owners_own_does_not() {
    let (mut app, id) = app();
    app.execute("mail.reply", json!({"id": id})).unwrap();
    app.execute("compose.editQuote", json!({})).unwrap();
    assert_eq!(crate::links::from_original(&app, WRITTEN).as_deref(), Some(CLEAN));
    assert_eq!(crate::links::from_original(&app, LIST), None);
    assert_eq!(crate::links::from_original(&app, "https://mine.example/?utm_source=me"), None);
}

#[test]
fn an_appointments_link_is_cleaned_and_the_meeting_is_joined_as_its_server_gave_it() {
    let (mut app, _) = app();
    let join = "https://meetings.shop.example/j/1?utm_source=server";
    let event = app
        .execute("calendar.new", json!({"title": "Visit", "start": "2026-10-14T09:00", "description": format!("{WRITTEN}\n{join}")}))
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    app.session.mailbox.event_mut(event).unwrap().online = Some(mailcraft_model::OnlineMeeting { join_url: join.into(), ..Default::default() });
    app.execute("ui.dialog", json!({"name": "editEvent", "id": event})).unwrap();
    let mut harness = window(app, (1280.0, 1100.0));
    let at = harness.get_by_label("shop.example/offer?id=7").rect().center();
    assert_eq!(click(&mut harness, at), [CLEAN]);
    right_click(&mut harness, at);
    assert_eq!(choose(&mut harness, "Open Original Link").0, [WRITTEN]);
    let at = harness.get_by_label("meetings.shop.example/j/1?utm_source=server").rect().center();
    assert_eq!(click(&mut harness, at), [join]);
    harness.state_mut().execute("ui.joinMeeting", json!({"event": event})).unwrap();
    harness.step();
    assert_eq!(urls(&harness.output().platform_output.commands), [join]);
}

#[test]
fn a_contacts_web_page_is_cleaned() {
    let (mut app, _) = app();
    app.execute("people.new", json!({"first": "Sam", "website": WRITTEN})).unwrap();
    app.execute("view.people", json!({})).unwrap();
    let mut harness = window(app, (1280.0, 900.0));
    let at = harness.get_by_label(WRITTEN).rect().center();
    assert_eq!(click(&mut harness, at), [CLEAN]);
    right_click(&mut harness, at);
    assert_eq!(choose(&mut harness, "Copy Original Link").1.as_deref(), Some(WRITTEN));
}

#[test]
fn an_agent_changes_the_setting_only_with_the_owners_yes() {
    let (app, _) = app();
    let verdict = mailcraft_engine::agent::check(&app.session, "ui.removeTrackingCodes", &json!({"value": false}), &[]);
    assert!(matches!(verdict, Verdict::Ask(Class::Settings, _)));
}

/// A link in a message that is an invitation may be the way into the meeting, at a service the
/// list doesn't know: every one of them stays.
#[test]
fn every_link_of_an_invitation_is_left_alone() {
    let (mut app, id) = app();
    app.session.mailbox.message_mut(id).unwrap().attachments.push(mailcraft_model::Attachment {
        name: "invite.ics".into(),
        mime: "text/calendar".into(),
        data: std::sync::Arc::new(b"BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nEND:VCALENDAR\r\n".to_vec()),
        ..Default::default()
    });
    let mut harness = window(app, (1280.0, 900.0));
    select(&mut harness, id);
    let at = on(&harness, id, "See the offer");
    assert_eq!(click(&mut harness, at), [WRITTEN]);
    assert_eq!(copy_address(&mut harness, json!({"url": WRITTEN})), WRITTEN);
    right_click(&mut harness, at);
    assert!(harness.query_by_label("Open Original Link").is_none());
}

fn key(harness: &mut Window, key: egui::Key, modifiers: egui::Modifiers) -> Option<String> {
    let mut copied = None;
    for pressed in [true, false] {
        harness.event(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
        harness.step();
        copied = copied.or_else(|| clipboard(harness));
    }
    for _ in 0..3 {
        harness.step();
        copied = copied.or_else(|| clipboard(harness));
    }
    copied
}

/// Shift+F10 and the Menu key open the menu of a link that has the keyboard.
#[test]
fn an_appointments_and_a_contacts_link_give_their_menu_to_the_keyboard() {
    let (mut first, _) = app();
    let event = first.execute("calendar.new", json!({"title": "Visit", "start": "2026-10-14T09:00", "description": WRITTEN})).unwrap()["id"]
        .as_u64()
        .unwrap();
    first.execute("ui.dialog", json!({"name": "editEvent", "id": event})).unwrap();
    let (mut second, _) = app();
    second.execute("people.new", json!({"first": "Sam", "website": WRITTEN})).unwrap();
    second.execute("view.people", json!({})).unwrap();
    for (app, link, pressed, modifiers) in
        [(first, "shop.example/offer?id=7", egui::Key::F10, egui::Modifiers::SHIFT), (second, WRITTEN, egui::Key::Menu, egui::Modifiers::NONE)]
    {
        let mut harness = window(app, (1280.0, 1100.0));
        harness.get_by_label(link).focus();
        harness.run_steps(3);
        key(&mut harness, pressed, modifiers);
        assert!(harness.query_by_label("Open Original Link").is_some(), "the menu opens for {link}");
        // Its first item has the keyboard, so that Enter alone chooses it.
        assert_eq!(key(&mut harness, egui::Key::Enter, egui::Modifiers::NONE).as_deref(), Some(CLEAN), "{link}");
        assert!(harness.query_by_label("Open Original Link").is_none());
    }
}

/// What a reply, a forward and an exported file carry is the link as it was written.
#[test]
fn a_reply_a_forward_and_an_export_keep_the_link_to_the_byte() {
    let written = format!("href=\"{}\"", WRITTEN.replace('&', "&amp;"));
    let (mut app, id) = app();
    for command in ["mail.reply", "mail.forward"] {
        app.execute(command, json!({"id": id})).unwrap();
        app.execute("compose.set", json!({"to": "sam@lumen-works.example"})).unwrap();
        let sent = app.execute("compose.send", json!({})).unwrap()["id"].as_u64().unwrap();
        let html = app.session.mailbox.message(sent).unwrap().body.html.clone().unwrap();
        assert!(html.contains(&written), "{command}: {html}");
    }
    let before = app.session.mailbox.message(id).unwrap().body.html.clone();
    let inbox = app.session.mailbox.inbox().unwrap();
    let data = app.execute("file.exportFolder", json!({"id": inbox})).unwrap()["data"].as_str().unwrap().to_string();
    let mut other = MailApp::new(Session::at(Mailbox::with_local_account("Sam", "sam@lumen-works.example"), NOW, 0), Services::default());
    other.execute("file.import", json!({"name": "inbox.mbox", "data": data})).unwrap();
    let mailbox = &other.session.mailbox;
    assert!(mailbox.folders.iter().any(|folder| mailbox.messages_in(folder.id).any(|m| m.body.html == before)), "{before:?}");
}
