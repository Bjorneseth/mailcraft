// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! A link from somebody else, as it is opened and as its address is copied: without its tracking
//! codes ([`mailcraft_link::without_tracking_codes`]) while the owner has that on. What is read,
//! quoted, sent and saved keeps the link as it was written. Every such place comes through here;
//! joining a meeting, unsubscribing, updates and MailCraft's own links don't.

use egui::{Key, Modifiers, OpenUrl, Popup, Response};
use mailcraft_link::{WebLink, without_tracking_codes};
use mailcraft_model::Message;

use crate::MailApp;

/// The most of a message's `List-Unsubscribe` lines that are looked at.
const MAX_HEADERS: usize = 8;

/// What holds for the links of one thing that is shown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Rules {
    /// The owner's "Remove tracking codes from links I open or copy".
    pub on: bool,
    /// Addresses never touched: the sender's unsubscribe addresses, a meeting's link to join by.
    pub keep: Vec<String>,
    /// They are an invitation's: none is touched, its way into the meeting may be at a service
    /// the list doesn't know.
    pub invitation: bool,
}

impl Rules {
    pub fn new(on: bool) -> Rules {
        Rules { on, ..Rules::default() }
    }

    /// The rules for the links of `message`.
    pub fn of(on: bool, message: &Message) -> Rules {
        let invitation = message.attachments.iter().any(|a| a.is_calendar() || a.kept_meeting.is_some());
        let keep = message.header_values("List-Unsubscribe").take(MAX_HEADERS).flat_map(mailcraft_model::unsubscribe::addresses).collect();
        Rules { on, keep, invitation }
    }

    /// The address `url` opens and copies as, when that isn't `url` itself.
    pub fn clean(&self, url: &str) -> Option<String> {
        if !self.on || self.invitation {
            return None;
        }
        let link = WebLink::parse(url.trim())?;
        if self.keep.iter().any(|kept| WebLink::parse(kept).as_ref() == Some(&link)) {
            return None;
        }
        without_tracking_codes(&link).map(WebLink::into_string)
    }

    /// What a link's tip says: where the address that will open leads, and that codes came off.
    pub fn tip(&self, url: &str) -> String {
        match self.clean(url) {
            Some(clean) => format!("{}\n{}", crate::reading::link_tip(&clean), removed()),
            None => crate::reading::link_tip(url),
        }
    }
}

pub(crate) fn removed() -> &'static str {
    tl!("Tracking codes removed")
}

/// A link of the text being written, when the original it answers or forwards holds it (Edit
/// original makes that text of the message): what it opens as. The owner's own links open as
/// they were written.
// lean: an address of the owner's that the original also holds counts as the original's.
pub(crate) fn from_original(app: &MailApp, url: &str) -> Option<String> {
    let original = app.session.mailbox.message(app.session.compose.as_ref()?.source?)?;
    let holds = |text: &str| text.contains(url) || (url.contains('&') && text.contains(&url.replace('&', "&amp;")));
    if !(original.body.html.as_deref().is_some_and(holds) || holds(&original.body.text)) {
        return None;
    }
    Rules::of(app.ui.remove_tracking_codes, original).clean(url)
}

/// The menu of a link drawn as a widget (an appointment's, a contact's), which there is only when
/// codes came off: the address that opens, and the original to open or copy. A right click opens
/// it, and so do Shift+F10 and the Menu key while the link has the keyboard.
pub(crate) fn menu(response: &Response, url: &str, rules: &Rules) {
    let Some(clean) = rules.clean(url) else { return };
    let ctx = &response.ctx;
    let by_key = response.has_focus() && ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::F10) || i.consume_key(Modifiers::NONE, Key::Menu));
    let at_link = response.id.with("menu-by-key");
    if by_key {
        Popup::open_id(ctx, Popup::default_response_id(response));
        ctx.data_mut(|d| d.insert_temp(at_link, true));
    } else if response.secondary_clicked() {
        ctx.data_mut(|d| d.remove_temp::<bool>(at_link));
    }
    let mut popup = Popup::context_menu(response);
    // Opened by key there is no pointer to open at: under the link.
    if ctx.data(|d| d.get_temp::<bool>(at_link)).is_some() {
        popup = popup.anchor(response.rect);
    }
    popup.show(|ui| {
        let mut first = by_key;
        let mut item = |ui: &mut egui::Ui, label: &str| {
            let item = crate::text_menu::menu_item(ui, true, label, "");
            if std::mem::take(&mut first) {
                item.request_focus();
            }
            item.clicked()
        };
        if item(ui, tl_later!("Copy Link Address")) {
            ui.ctx().copy_text(clean.clone());
            ui.close();
        }
        if item(ui, tl_later!("Open Original Link")) {
            ui.ctx().open_url(OpenUrl::new_tab(url.to_string()));
            ui.close();
        }
        if item(ui, tl_later!("Copy Original Link")) {
            ui.ctx().copy_text(url.to_string());
            ui.close();
        }
    });
}
