// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Accounts that collapse by themselves in the folder pane: one open at a time, after some minutes
//! without use, and the ones that are kept open. (egui's clock is set by hand: no test waits.)

use egui_kittest::kittest::Queryable;
use mailcraft_model::{FolderKind, Id};
use serde_json::{Value, json};

use crate::nav::tests::window;
use crate::nav::{ALL_ACCOUNTS, FAVORITES};
use crate::{MailApp, UiState};

type Window = egui_kittest::Harness<'static, MailApp>;

/// The sample's account and two more, all open.
fn three() -> (Window, [Id; 3]) {
    let mut w = window();
    let first = w.state().session.mailbox.accounts[0].id;
    let mut add = |email: &str| w.state_mut().session.run("account.add", &json!({"email": email})).unwrap()["id"].as_u64().unwrap();
    let ids = [first, add("work@example.org"), add("family@example.org")];
    w.run_steps(3);
    (w, ids)
}

fn run(w: &mut Window, id: &str, params: Value) -> Value {
    let answer = w.state_mut().execute(id, params).unwrap();
    w.run_steps(3);
    answer
}

fn open(w: &Window, ids: &[Id]) -> Vec<Id> {
    ids.iter().copied().filter(|id| !w.state().ui.collapsed_folders.contains(id)).collect()
}

/// Lets `seconds` go by on egui's clock.
fn pass(w: &mut Window, seconds: f64) {
    let now = w.ctx.input(|i| i.time);
    w.input_mut().time = Some(now + seconds);
    w.step();
    w.input_mut().time = None;
    w.run_steps(2);
}

fn click(w: &mut Window, pos: egui::Pos2) {
    w.event(egui::Event::PointerMoved(pos));
    w.step();
    for pressed in [true, false] {
        w.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
        w.step();
    }
    w.run_steps(3);
}

#[test]
fn off_unless_turned_on_and_the_choices_are_remembered() {
    let (mut w, ids) = three();
    pass(&mut w, 100_000.0);
    assert_eq!(open(&w, &ids), ids, "nothing collapses by itself");
    run(&mut w, "ui.oneAccountOpen", json!({}));
    run(&mut w, "ui.collapseAccountsAfter", json!({"minutes": 15}));
    run(&mut w, "ui.keepAccountOpen", json!({"id": ids[2]}));
    let saved = serde_json::to_value(w.state().prefs()).unwrap();
    assert_eq!((&saved["oneAccountOpen"], &saved["collapseAccountsAfter"], &saved["accountsKeptOpen"]), (&json!(true), &json!(15), &json!([ids[2]])));
    let back: UiState = serde_json::from_value(saved).unwrap();
    assert!(back.one_account_open && back.collapse_accounts_after == 15 && back.accounts_kept_open == [ids[2]]);
    // Settings saved before there was any of this.
    let old: UiState = serde_json::from_value(json!({})).unwrap();
    assert!(!old.one_account_open && old.collapse_accounts_after == 0 && old.accounts_kept_open.is_empty());
}

#[test]
fn a_click_on_an_account_collapses_the_others() {
    let (mut w, ids) = three();
    // (Tall enough for every heading to be on screen.)
    w.set_size(egui::vec2(1280.0, 1400.0));
    let [first, work, family] = ids;
    run(&mut w, "ui.oneAccountOpen", json!({"value": true}));
    assert_eq!(open(&w, &ids), [first], "the account in view stays");
    for id in [family, work] {
        let heading = w.state().hit.rect("folderHeading", id).unwrap();
        click(&mut w, heading.center());
        assert_eq!(open(&w, &ids), [id]);
        let inbox = w.state().session.mailbox.folder_of_kind(id, FolderKind::Inbox).unwrap();
        assert!(w.state().hit.rect("folder", inbox).is_some(), "its folders are listed");
    }
    assert!(!w.state().ui.collapsed_folders.contains(&FAVORITES) && !w.state().ui.collapsed_folders.contains(&ALL_ACCOUNTS));
    // The open one collapses as ever, and none is opened instead.
    run(&mut w, "ui.toggleFolder", json!({"id": work}));
    assert!(open(&w, &ids).is_empty());
}

#[test]
fn an_account_kept_open_neither_collapses_nor_collapses_the_others() {
    let (mut w, ids) = three();
    let [first, work, family] = ids;
    run(&mut w, "ui.keepAccountOpen", json!({"id": family, "value": true}));
    run(&mut w, "ui.oneAccountOpen", json!({"value": true}));
    assert_eq!(open(&w, &ids), [first, family]);
    run(&mut w, "ui.toggleFolder", json!({"id": work}));
    assert_eq!(open(&w, &ids), [work, family]);
    // Collapsed and opened by hand, it leaves the other as it is.
    run(&mut w, "ui.toggleFolder", json!({"id": family}));
    run(&mut w, "ui.toggleFolder", json!({"id": family}));
    assert_eq!(open(&w, &ids), [work, family]);
    // No longer kept: one again, the one opened last.
    run(&mut w, "ui.keepAccountOpen", json!({"id": family, "value": false}));
    assert_eq!(open(&w, &ids), [work]);
}

#[test]
fn an_account_added_later_doesnt_make_two_open() {
    let (mut w, ids) = three();
    run(&mut w, "ui.oneAccountOpen", json!({"value": true}));
    let new = w.state_mut().session.run("account.add", &json!({"email": "club@example.org"})).unwrap()["id"].as_u64().unwrap();
    w.run_steps(3);
    assert_eq!(open(&w, &[ids[0], ids[1], ids[2], new]), [ids[0]]);
}

#[test]
fn an_unused_account_collapses_after_the_time_and_not_before() {
    let (mut w, ids) = three();
    let [first, work, family] = ids;
    run(&mut w, "ui.keepAccountOpen", json!({"id": family, "value": true}));
    run(&mut w, "ui.collapseAccountsAfter", json!({"minutes": 5}));
    pass(&mut w, 290.0);
    assert_eq!(open(&w, &ids), ids);
    pass(&mut w, 15.0);
    assert_eq!(open(&w, &ids), [first, family], "the account in view and the one kept open stay");
    // Opened again, it has the whole time again.
    run(&mut w, "ui.toggleFolder", json!({"id": work}));
    pass(&mut w, 290.0);
    assert_eq!(open(&w, &ids), ids);
    // A folder of it in view: in use, however long; the other account is left behind instead.
    let inbox = w.state().session.mailbox.folder_of_kind(work, FolderKind::Inbox).unwrap();
    run(&mut w, "folder.select", json!({"id": inbox}));
    pass(&mut w, 299.0);
    pass(&mut w, 299.0);
    assert_eq!(open(&w, &ids), [work, family]);
    // Never again.
    run(&mut w, "ui.collapseAccountsAfter", json!({"minutes": 0}));
    run(&mut w, "ui.toggleFolder", json!({"id": first}));
    pass(&mut w, 100_000.0);
    assert_eq!(open(&w, &ids), ids);
}

#[test]
fn nothing_collapses_while_the_button_is_held_down() {
    let (mut w, ids) = three();
    run(&mut w, "ui.collapseAccountsAfter", json!({"minutes": 1}));
    let pos = w.state().hit.rect("folderHeading", ids[0]).unwrap().center();
    let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    w.event(egui::Event::PointerMoved(pos));
    w.event(button(true));
    w.step();
    pass(&mut w, 90.0);
    assert_eq!(open(&w, &ids), ids);
    w.event(egui::Event::PointerMoved(egui::pos2(900.0, 500.0)));
    w.event(button(false));
    w.step();
    pass(&mut w, 10.0);
    assert_eq!(open(&w, &ids), [ids[0]]);
}

/// Opening an account far down, with a long one above it that folds away: its heading stays in sight.
#[test]
fn the_heading_that_was_clicked_stays_in_view() {
    let (mut w, ids) = three();
    let [first, _, family] = ids;
    for n in 0..80 {
        w.state_mut().session.run("folder.new", &json!({"name": format!("Folder {n}"), "account": first})).unwrap();
    }
    run(&mut w, "ui.oneAccountOpen", json!({"value": true}));
    let pane = w.state().folding.pane.unwrap();
    w.event(egui::Event::PointerMoved(pane.center()));
    w.step();
    w.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -10_000.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Trackpad,
        modifiers: egui::Modifiers::NONE,
    });
    w.run_steps(60);
    let heading = w.state().hit.rect("folderHeading", family).unwrap();
    assert!(pane.contains(heading.center()), "scrolled to the end: {heading:?}");
    click(&mut w, heading.center());
    w.run_steps(5);
    assert_eq!(open(&w, &ids), [family]);
    let heading = w.state().hit.rect("folderHeading", family).unwrap();
    assert!(pane.contains(heading.center()), "{heading:?} in {pane:?}");
}

#[test]
fn collapse_all_accounts_and_wrong_values() {
    let (mut w, ids) = three();
    run(&mut w, "ui.keepAccountOpen", json!({"id": ids[1]}));
    run(&mut w, "ui.collapseAccounts", json!({}));
    assert_eq!(open(&w, &ids), [ids[1]], "all but the one kept open");
    let app = w.state_mut();
    for (id, params) in [
        ("ui.oneAccountOpen", json!({"value": "yes"})),
        ("ui.collapseAccountsAfter", json!({})),
        ("ui.collapseAccountsAfter", json!({"minutes": -1})),
        ("ui.collapseAccountsAfter", json!({"minutes": 1441})),
        ("ui.keepAccountOpen", json!({})),
        ("ui.keepAccountOpen", json!({"id": 999_999_999})),
        ("ui.keepAccountOpen", json!({"id": ids[0], "value": null})),
    ] {
        assert!(app.execute(id, params.clone()).is_err(), "{id} {params}");
    }
    assert!(!app.ui.one_account_open && app.ui.collapse_accounts_after == 0 && app.ui.accounts_kept_open == [ids[1]]);
}

/// The menu of an account's heading keeps it open: it expands at once, and stays when the rest collapse.
#[test]
fn the_headings_menu_keeps_an_account_open() {
    let (mut w, ids) = three();
    let [first, work, family] = ids;
    run(&mut w, "ui.collapseAccounts", json!({}));
    let pos = w.state().hit.rect("folderHeading", first).unwrap().center();
    w.event(egui::Event::PointerMoved(pos));
    w.step();
    for pressed in [true, false] {
        w.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE });
        w.step();
    }
    w.run_steps(3);
    w.get_by_label_contains("Collapse Accounts").click();
    w.run_steps(3);
    // What is for this account alone, then what is for all of them.
    let (own, all) = (w.get_by_label_contains("Only for ").rect(), w.get_by_label("For all accounts").rect());
    let (keep, one) = (w.get_by_label_contains("Don't Collapse This").rect(), w.get_by_label_contains("Only One Account").rect());
    assert!(own.max.y <= keep.min.y && keep.max.y < all.min.y && all.max.y <= one.min.y);
    w.get_by_label_contains("Don't Collapse This Account Automatically").click();
    w.run_steps(3);
    assert_eq!(w.state().ui.accounts_kept_open, [first]);
    assert_eq!(open(&w, &ids), [first], "expanded at once");
    // Two always open, and one at a time of the rest.
    run(&mut w, "ui.keepAccountOpen", json!({"id": work, "value": true}));
    run(&mut w, "ui.oneAccountOpen", json!({"value": true}));
    run(&mut w, "ui.toggleFolder", json!({"id": family}));
    assert_eq!(open(&w, &ids), ids);
    run(&mut w, "ui.collapseAccounts", json!({}));
    assert_eq!(open(&w, &ids), [first, work]);
}

/// The menu in View › Layout lists every account, and a click on one leaves it out.
#[test]
fn the_ribbons_menu_lists_the_accounts_to_leave_alone() {
    let (mut w, ids) = three();
    for email in ["sales@example.org", "support@example.org", "club@example.org"] {
        w.state_mut().session.run("account.add", &json!({"email": email})).unwrap();
    }
    run(&mut w, "ui.collapseAccounts", json!({}));
    run(&mut w, "ui.tab", json!({"tab": "View"}));
    w.get_by_label("Collapse Accounts").click();
    w.run_steps(3);
    assert!(w.query_by_label("Don't collapse these accounts automatically").is_some());
    // All six are in sight: the list is as tall as its rows, none cut off.
    let row = |label: &str| w.get_by_label(label).rect();
    let (family, club) = (row("✓ family@example.org"), row("✓ club@example.org"));
    let popup = w.state().hit.rect("ribbonPopup", 0).unwrap();
    assert!(club.min.y > family.max.y && club.max.y <= popup.max.y, "{club:?} in {popup:?}");
    // (The button's label is the invisible mark and the name; the heading's the name alone.)
    w.get_by_label("✓ family@example.org").click();
    w.run_steps(3);
    assert_eq!(w.state().ui.accounts_kept_open, [ids[2]]);
    assert_eq!(open(&w, &ids), [ids[2]]);
}

/// New mail expands its account, beside the one the owner opened; the next one opened collapses both.
#[test]
fn new_mail_expands_its_account_when_the_owner_wants_it() {
    let (mut w, ids) = three();
    let [first, work, family] = ids;
    run(&mut w, "ui.oneAccountOpen", json!({"value": true}));
    let mail = |w: &mut Window, id: Id| {
        w.state_mut().new_mail_in([id].into_iter());
        w.run_steps(3);
    };
    mail(&mut w, work);
    assert_eq!(open(&w, &ids), [first], "off unless turned on");
    run(&mut w, "ui.expandAccountsWithNewMail", json!({"value": true}));
    assert_eq!(serde_json::to_value(w.state().prefs()).unwrap()["expandAccountsWithNewMail"], true);
    mail(&mut w, work);
    assert_eq!(open(&w, &ids), [first, work], "the one the owner has open stays");
    run(&mut w, "ui.toggleFolder", json!({"id": family}));
    assert_eq!(open(&w, &ids), [family]);
    // One that is open already, and one that is gone: nothing changes.
    mail(&mut w, family);
    mail(&mut w, 999_999_999);
    assert_eq!(open(&w, &ids), [family]);
    // Not used, it collapses after the time like any other.
    run(&mut w, "ui.collapseAccountsAfter", json!({"minutes": 5}));
    mail(&mut w, work);
    assert_eq!(open(&w, &ids), [work, family]);
    pass(&mut w, 290.0);
    assert_eq!(open(&w, &ids), [work, family]);
    pass(&mut w, 15.0);
    assert!(open(&w, &ids).is_empty());
}

/// Rows don't move under a pointer that holds something: the account expands once it is let go.
#[test]
fn new_mail_waits_while_the_button_is_held_down() {
    let (mut w, ids) = three();
    run(&mut w, "ui.expandAccountsWithNewMail", json!({}));
    run(&mut w, "ui.collapseAccounts", json!({}));
    let pos = egui::pos2(900.0, 500.0);
    let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    w.event(egui::Event::PointerMoved(pos));
    w.event(button(true));
    w.step();
    w.state_mut().new_mail_in([ids[1]].into_iter());
    w.run_steps(3);
    assert!(open(&w, &ids).is_empty());
    w.event(button(false));
    w.run_steps(4);
    assert_eq!(open(&w, &ids), [ids[1]]);
}
