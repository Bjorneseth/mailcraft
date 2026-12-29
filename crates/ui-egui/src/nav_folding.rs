// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The accounts of the folder pane collapse by themselves, when the owner wants that: only one is
//! open at a time (`ui.oneAccountOpen`), or one that isn't used is collapsed after some minutes
//! (`ui.collapseAccountsAfter`). And one that gets new mail can expand by itself
//! (`ui.expandAccountsWithNewMail`). All are off unless turned on, and an account that is kept open
//! (`ui.keepAccountOpen`) is never collapsed by them. All Accounts, Favorites and the folders inside an
//! account are never touched.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use egui::{Rect, Ui};
use mailcraft_model::Id;
use serde_json::{Value, json};

use crate::MailApp;
use crate::widgets::{mi, mi_check};

/// The longest an unused account can be left open: a day.
pub(crate) const MOST_MINUTES: u32 = 1_440;
/// The times View › Layout › Collapse Accounts offers (0: never).
const CHOICES: [u32; 5] = [0, 5, 15, 30, 60];
/// The most room the menu's list of accounts takes before it scrolls.
const ACCOUNTS_HEIGHT: f32 = 260.0;
/// While the pointer moves over the pane nothing folds away under it: how long it has to rest.
const POINTER_REST: f32 = 3.0;

/// What the window remembers of it while it runs; nothing here is saved.
#[derive(Default)]
pub(crate) struct Folding {
    /// When each open account was last used, by egui's clock (seconds).
    used: HashMap<Id, f64>,
    /// The account opened last: the one that stays when only one may be open.
    last: Option<Id>,
    /// The accounts that got new mail and wait to be expanded until nothing is done in the pane.
    mail: HashSet<Id>,
    /// The ones new mail expanded: open beside the one that may be, until the owner opens another.
    by_mail: HashSet<Id>,
    /// A heading to bring back into view: what folded away above it moved it.
    pub(crate) reveal: Option<Id>,
    /// Where the pane was drawn last.
    pub(crate) pane: Option<Rect>,
}

impl MailApp {
    /// `ui.toggleFolder`: a folder, or a heading of the pane, collapsed or expanded.
    pub(crate) fn toggle_folder(&mut self, id: Id) -> Value {
        if let Some(i) = self.ui.collapsed_folders.iter().position(|x| *x == id) {
            self.ui.collapsed_folders.remove(i);
            if self.session.mailbox.account(id).is_some() {
                // Its time starts again.
                self.folding.used.remove(&id);
                self.folding.by_mail.clear();
                if !self.ui.accounts_kept_open.contains(&id) {
                    self.folding.last = Some(id);
                    if self.keep_one_account_open() {
                        self.folding.reveal = Some(id);
                    }
                }
            }
        } else {
            self.ui.collapsed_folders.push(id);
        }
        json!({"collapsed": self.ui.collapsed_folders.contains(&id)})
    }

    /// The accounts open in the pane that may be collapsed by themselves, top to bottom.
    fn accounts_open(&self) -> Vec<Id> {
        let (folded, kept) = (&self.ui.collapsed_folders, &self.ui.accounts_kept_open);
        self.session.mailbox.pane_order().into_iter().map(|a| a.id).filter(|id| !folded.contains(id) && !kept.contains(id)).collect()
    }

    /// The account whose folder the message list shows; none for a list of All Accounts.
    fn account_in_view(&self) -> Option<Id> {
        if mailcraft_engine::unified::of(&self.session).is_some() {
            return None;
        }
        self.session.mailbox.folder(self.session.view.folder).map(|f| f.account)
    }

    /// With `ui.oneAccountOpen` on, collapses every open account but one: the one opened last, else
    /// the one in view, else the first. Whether any was collapsed.
    fn keep_one_account_open(&mut self) -> bool {
        if !self.ui.one_account_open {
            return false;
        }
        let mut open = self.accounts_open();
        open.retain(|id| !self.folding.by_mail.contains(id));
        if open.len() < 2 {
            return false;
        }
        let stays = [self.folding.last, self.account_in_view()].into_iter().flatten().find(|id| open.contains(id)).or(open.first().copied());
        self.ui.collapsed_folders.extend(open.into_iter().filter(|id| Some(*id) != stays));
        true
    }

    /// Each frame: an account that was added or is no longer kept open doesn't make two, and one
    /// that hasn't been used for as long as the owner said is collapsed. The account in view is
    /// in use, and nothing folds away under a pointer at work in the pane, a drag or a menu.
    pub(crate) fn folding_tick(&mut self, ctx: &egui::Context) {
        let (now, busy) = ctx.input(|i| {
            let over = self.folding.pane.zip(i.pointer.latest_pos()).is_some_and(|(pane, at)| pane.contains(at));
            (i.time, i.pointer.any_down() || (over && i.pointer.time_since_last_movement() < POINTER_REST))
        });
        let busy = busy || egui::Popup::is_any_open(ctx);
        if !self.folding.mail.is_empty() {
            if busy {
                ctx.request_repaint_after(Duration::from_secs_f32(POINTER_REST));
            } else {
                for id in std::mem::take(&mut self.folding.mail) {
                    self.expand_for_mail(id);
                }
                ctx.request_repaint();
            }
        }
        let folded = &self.ui.collapsed_folders;
        self.folding.by_mail.retain(|id| !folded.contains(id));
        if self.ui.one_account_open {
            self.keep_one_account_open();
        }
        if self.ui.collapse_accounts_after == 0 {
            self.folding.used.clear();
            return;
        }
        let limit = f64::from(self.ui.collapse_accounts_after) * 60.0;
        let (open, in_view) = (self.accounts_open(), self.account_in_view());
        self.folding.used.retain(|id, _| open.contains(id));
        let mut next = f64::INFINITY;
        for id in open {
            let used = self.folding.used.entry(id).or_insert(now);
            if in_view == Some(id) {
                *used = now;
                continue;
            }
            let left = *used + limit - now;
            if left > 0.0 {
                next = next.min(left);
            } else if busy {
                next = next.min(f64::from(POINTER_REST));
            } else {
                self.folding.used.remove(&id);
                self.ui.collapsed_folders.push(id);
                ctx.request_repaint();
            }
        }
        if next.is_finite() {
            ctx.request_repaint_after(Duration::from_secs_f64(next.max(0.1)));
        }
    }

    /// New mail arrived in these accounts' Inboxes ([`crate::alerts`], whether or not an alert is
    /// shown for it): with `ui.expandAccountsWithNewMail` on, they expand.
    pub(crate) fn new_mail_in(&mut self, accounts: impl Iterator<Item = Id>) {
        if self.ui.expand_accounts_with_new_mail {
            self.folding.mail.extend(accounts);
        }
    }

    /// Expands `id` for its new mail. It doesn't collapse the account the owner has open, and its
    /// time without use starts now.
    fn expand_for_mail(&mut self, id: Id) {
        self.folding.used.remove(&id);
        if self.session.mailbox.account(id).is_some()
            && let Some(i) = self.ui.collapsed_folders.iter().position(|x| *x == id)
        {
            self.ui.collapsed_folders.remove(i);
            self.folding.by_mail.insert(id);
        }
    }

    /// `ui.collapseAccountsAfter`.
    pub(crate) fn collapse_accounts_after(&mut self, p: &Value) -> Result<Value, String> {
        let minutes = p.get("minutes").and_then(Value::as_u64).and_then(|m| u32::try_from(m).ok()).filter(|m| *m <= MOST_MINUTES);
        let Some(minutes) = minutes else { return Err(format!("`minutes` is 0 (never) to {MOST_MINUTES}")) };
        self.ui.collapse_accounts_after = minutes;
        // Every account gets the whole time from now.
        self.folding.used.clear();
        Ok(json!({"minutes": minutes}))
    }

    /// `ui.keepAccountOpen`.
    pub(crate) fn keep_account_open(&mut self, p: &Value) -> Result<Value, String> {
        let id = p.get("id").and_then(Value::as_u64).ok_or("missing `id`")?;
        if self.session.mailbox.account(id).is_none() {
            return Err(format!("no account {id}"));
        }
        let value = crate::switched(p, self.ui.accounts_kept_open.contains(&id))?;
        self.ui.accounts_kept_open.retain(|x| *x != id);
        if value {
            self.ui.accounts_kept_open.push(id);
            // Kept open, so open now.
            self.ui.collapsed_folders.retain(|x| *x != id);
        }
        self.folding.used.remove(&id);
        Ok(json!({"id": id, "value": value}))
    }

    /// `ui.collapseAccounts`: every account but the ones kept open.
    pub(crate) fn collapse_accounts(&mut self) -> Value {
        let open = self.accounts_open();
        self.ui.collapsed_folders.extend(&open);
        json!({"collapsed": open})
    }
}

/// Collapse Accounts. In the menu of an account's heading (`account`) what is for that account
/// alone comes first, under its name, and what is for every account after it, under a heading of
/// its own; in View › Layout there is only the latter, with a list of the accounts at the end.
pub(crate) fn menu(ui: &mut Ui, app: &mut MailApp, account: Option<Id>) {
    if let Some(a) = account.and_then(|id| app.session.mailbox.account(id)) {
        let (id, name) = (a.id, crate::nav::heading_name(app, a));
        let name = if name.is_empty() { tl!("Mailbox").to_string() } else { name };
        scope_heading(ui, &crate::i18n::fmt(tl!("Only for {account}"), &[("account", &name)]));
        keep_item(ui, app, id, tl!("Don't Collapse This Account Automatically"));
        ui.add_space(4.0);
        ui.separator();
        ui.add_space(4.0);
        scope_heading(ui, tl!("For all accounts"));
    }
    mi(ui, app, "Collapse All Accounts", "ui.collapseAccounts", json!({}));
    let one = app.ui.one_account_open;
    mi_check(ui, app, "Only One Account Open at a Time", one, "ui.oneAccountOpen", json!({"value": !one}));
    let mail = app.ui.expand_accounts_with_new_mail;
    mi_check(ui, app, "Expand Accounts That Get New Mail", mail, "ui.expandAccountsWithNewMail", json!({"value": !mail}));
    ui.separator();
    ui.weak(tl!("Collapse accounts I'm not using"));
    let after = app.ui.collapse_accounts_after;
    // (A time set by a command is listed too, so that one line is always checked.)
    let mut choices = CHOICES.to_vec();
    if !choices.contains(&after) {
        choices.push(after);
        choices.sort_unstable();
    }
    for minutes in choices {
        let label = if minutes == 0 { tl!("Never").to_string() } else { tln!(minutes, "After {n} minute", "After {n} minutes") };
        mi_check(ui, app, &label, minutes == after, "ui.collapseAccountsAfter", json!({"minutes": minutes}));
    }
    if account.is_some() {
        return;
    }
    ui.separator();
    ui.weak(tl!("Don't collapse these accounts automatically"));
    let accounts: Vec<(Id, String)> = app.session.mailbox.pane_order().into_iter().map(|a| (a.id, crate::nav::heading_name(app, a))).collect();
    // (A popup says it has less room than it has: without the least height the last accounts are cut off.)
    egui::ScrollArea::vertical().max_height(ACCOUNTS_HEIGHT).min_scrolled_height(ACCOUNTS_HEIGHT).show(ui, |ui| {
        for (id, name) in accounts {
            keep_item(ui, app, id, if name.is_empty() { tl!("Mailbox") } else { &name });
        }
    });
}

/// Says which accounts the lines under it are for: bold and in the accent colour, so that it isn't
/// read as one of them.
fn scope_heading(ui: &mut Ui, text: &str) {
    let color = crate::theme::Tokens::get(ui.ctx()).accent_text;
    ui.label(egui::RichText::new(text).font(crate::theme::bold(13.0)).color(color));
    ui.add_space(2.0);
}

/// A line that turns `ui.keepAccountOpen` over for `id`. (Not `mi_check`, which would look an
/// account's name up among the interface's texts.)
fn keep_item(ui: &mut Ui, app: &mut MailApp, id: Id, label: &str) {
    let kept = app.ui.accounts_kept_open.contains(&id);
    let mark = egui::RichText::new("✓");
    let mark = if kept { mark } else { mark.color(egui::Color32::TRANSPARENT) };
    if ui.add(egui::Button::new((mark, label)).selected(kept).min_size(egui::vec2(190.0, 0.0))).clicked() {
        let _ = app.run("ui.keepAccountOpen", json!({"id": id, "value": !kept}));
        ui.close();
    }
}

/// Collapse Accounts in the menu of an account's heading, with two accounts at least.
pub(crate) fn heading_menu(ui: &mut Ui, app: &mut MailApp, id: Id) {
    if !mailcraft_engine::unified::offered(&app.session.mailbox) {
        return;
    }
    ui.menu_button(tl!("Collapse Accounts"), |ui| menu(ui, app, Some(id)));
    ui.separator();
}
