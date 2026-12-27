// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The Exit item at the foot of the File column (#3375): it quits MailCraft the way the tray
//! icon's Quit does — the app's own quit, never a hide to the system tray — and stands at the
//! foot of the column on every page. The browser build has no app to quit, so it has no Exit.

use mailcraft_engine::Session;
use serde_json::json;

use crate::{MailApp, Services};

/// Wednesday 2026-10-14 16:00 UTC, as the tests' clock.
const NOW: i64 = 1_791_993_600;

fn app() -> MailApp {
    let mut app = MailApp::new(Session::at(mailcraft_engine::sample::mailbox(NOW, 0), NOW, 0), Services::default());
    app.autosave = false;
    app
}

/// The whole window in a harness that is kept, for tests that click and look at the result.
fn window(app: MailApp) -> egui_kittest::Harness<'static, MailApp> {
    let mut harness =
        egui_kittest::Harness::builder().with_accessibility_check(false).allow_missing_glyphs().with_size(egui::vec2(1280.0, 800.0)).build_ui_state(
            |ui, app: &mut MailApp| {
                let ctx = ui.ctx().clone();
                app.logic(&ctx);
                app.ui(ui);
            },
            app,
        );
    harness.run_steps(3);
    harness
}

fn click_at(harness: &mut egui_kittest::Harness<'static, MailApp>, pos: egui::Pos2) {
    harness.event(egui::Event::PointerMoved(pos));
    harness.step();
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
        harness.step();
    }
    harness.run_steps(2);
}

/// Where the Exit item stands, as the window records it.
fn exit_rect(harness: &egui_kittest::Harness<'static, MailApp>) -> Option<egui::Rect> {
    harness.state().hit.rect("backstageExit", 0)
}

#[cfg(not(target_arch = "wasm32"))]
mod desktop {
    use super::*;

    /// The File column ends with an Exit item at its foot, below the pages, and clicking it
    /// asks the app to quit — the close button's hide to the system tray is the host's to
    /// decide, and an explicit quit never takes that road.
    #[test]
    fn the_file_column_ends_with_an_exit_item_that_quits() {
        let mut harness = window(app());
        harness.state_mut().execute("ui.backstage", json!({"value": true})).unwrap();
        harness.run_steps(2);
        let rect = exit_rect(&harness).expect("the File column has an Exit item");
        // At the foot of the window's column: the pages stand above it, and the column is the
        // 210-point one down the window's left, well short of its middle.
        assert!(rect.center().y > 740.0, "Exit stands at the foot of the column, at {rect:?}");
        assert!(rect.max.x <= 300.0, "Exit stands in the column at the window's left, at {rect:?}");
        click_at(&mut harness, rect.center());
        assert!(harness.state().quit_requested, "Exit quits MailCraft");
    }

    /// The Exit item stands at the foot of the column on every page, and quitting works from the
    /// Options page too — where the "Close to system tray" switch is, the page the issue was
    /// raised on (#3375).
    #[test]
    fn exit_stands_at_the_foot_of_the_column_on_every_page() {
        for page in ["info", "open", "options", "signatures", "about"] {
            let mut harness = window(app());
            harness.state_mut().execute("ui.backstage", json!({"value": true, "page": page})).unwrap();
            harness.run_steps(2);
            let rect = exit_rect(&harness).unwrap_or_else(|| panic!("the File column has an Exit item on the {page} page"));
            assert!(rect.center().y > 740.0, "{page}: Exit stands at the foot of the column, at {rect:?}");
            if page == "options" {
                harness.state_mut().ui.close_to_tray = true;
                harness.run_steps(1);
                let rect = exit_rect(&harness).expect("the Exit item is still there");
                click_at(&mut harness, rect.center());
                assert!(harness.state().quit_requested, "Exit quits even with Close to system tray on");
            }
        }
    }

    /// The review's smallest window: 760×480 physical at a 175% interface size lays the column
    /// out 274 points tall — too short for five 36-point page rows above the Exit footer, where
    /// the list reached into the footer's band and the top of the Exit item activated the page
    /// under it. The pages scroll above the band there, so the top of the item is its own:
    /// clicking it quits, and the page under it no longer shadows the click (#3375 review).
    #[test]
    fn the_exit_item_is_wholly_its_own_when_the_column_is_short() {
        let short = || -> egui_kittest::Harness<'static, MailApp> {
            let mut harness = egui_kittest::Harness::builder()
                .with_accessibility_check(false)
                .allow_missing_glyphs()
                .with_size(egui::vec2(760.0, 480.0))
                .build_ui_state(
                    |ui, app: &mut MailApp| {
                        let ctx = ui.ctx().clone();
                        app.logic(&ctx);
                        app.ui(ui);
                    },
                    app(),
                );
            harness.state_mut().execute("ui.interfaceSize", json!({"value": 175})).unwrap();
            harness.run_steps(3);
            // The harness has no native windows, so a reminder the sample mailbox has due would
            // be embedded over the main viewport, right over the top of the Exit row; the real
            // app gives it a window of its own, where it cannot reach the File column.
            harness.state_mut().execute("ui.dismissReminder", json!({"all": true})).unwrap();
            harness.state_mut().execute("ui.backstage", json!({"value": true, "page": "info"})).unwrap();
            harness.run_steps(2);
            harness
        };
        let mut harness = short();
        let rect = exit_rect(&harness).expect("the File column has an Exit item");
        // At the foot of the short column, wholly on screen.
        assert!(rect.max.y <= 274.0, "Exit stands wholly on screen at the foot of the column, at {rect:?}");
        // Each page row is its own at this size: clicking it opens that page, so the rows stay
        // reachable above the footer and nothing shadows them (#3375 review). The loop ends on
        // Info, the page the column opened on, for the Exit click below.
        for code in ["open", "options", "signatures", "about", "info"] {
            let row = harness.state().hit.rect(&format!("backstagePage_{code}"), 0).unwrap_or_else(|| panic!("the {code} page row is there"));
            click_at(&mut harness, row.center());
            assert_eq!(harness.state().ui.backstage_page, code, "clicking the {code} row opens that page");
        }
        // The top of the item is its own: clicking it quits, and the page under it does not take
        // the click — there the page list reached into the footer's band (#3375 review).
        let rect = exit_rect(&harness).expect("the File column has an Exit item");
        click_at(&mut harness, egui::pos2(rect.center().x, rect.min.y + 2.0));
        assert!(harness.state().quit_requested, "the top of Exit quits MailCraft");
        assert_eq!(harness.state().ui.backstage_page, "info", "the top of Exit does not activate the page under it");
    }

    /// At an interface size where five page rows no longer fit above the Exit footer the list
    /// scrolls, and a row scrolled out of sight is recorded with only the part the viewport shows,
    /// or not at all — so a click by name on a page opens it and never presses the Exit item that
    /// lies behind where the row's whole rectangle used to reach (#3375 review).
    #[test]
    fn a_page_row_out_of_sight_records_no_region_over_exit() {
        let mut harness = egui_kittest::Harness::builder()
            .with_accessibility_check(false)
            .allow_missing_glyphs()
            .with_size(egui::vec2(760.0, 480.0))
            .build_ui_state(
                |ui, app: &mut MailApp| {
                    let ctx = ui.ctx().clone();
                    app.logic(&ctx);
                    app.ui(ui);
                },
                app(),
            );
        // 200 is the largest interface size, so with the smallest window this is where the five
        // rows stop fitting above the footer and the list has to scroll.
        harness.state_mut().execute("ui.interfaceSize", json!({"value": 200})).unwrap();
        harness.run_steps(3);
        harness.state_mut().execute("ui.dismissReminder", json!({"all": true})).unwrap();
        harness.state_mut().execute("ui.backstage", json!({"value": true, "page": "info"})).unwrap();
        harness.run_steps(2);
        let exit = exit_rect(&harness).expect("the File column has an Exit item");
        // No recorded page row reaches into the Exit item. A row the scroll hides is recorded with
        // only the part the viewport shows, or not at all, so a click by name on it lands on the
        // row — never on the footer's item, which the row's whole rectangle used to cover (#3375).
        for code in ["info", "open", "options", "signatures", "about"] {
            if let Some(row) = harness.state().hit.rect(&format!("backstagePage_{code}"), 0) {
                assert!(!row.intersects(exit), "the {code} row's hit region stays out of the Exit item, at {row:?} vs {exit:?}");
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod browser {
    use super::*;

    /// A browser page has no app to quit, so the browser build's File column has no Exit item.
    #[test]
    fn the_browser_build_has_no_exit_item() {
        let mut harness = window(app());
        harness.state_mut().execute("ui.backstage", json!({"value": true})).unwrap();
        harness.run_steps(2);
        assert!(exit_rect(&harness).is_none(), "the browser build has no Exit item");
    }
}
