use super::{heading, text};
use crate::{
    devices::{Keyboard, Link},
    passkey::Passkey,
};
use gtk::{Orientation, prelude::*};

pub(super) struct Prompt {
    pub page: gtk::ScrolledWindow,
    pub cancel: gtk::Button,
    digits: gtk::Label,
    instruction: gtk::Label,
    count: gtk::Label,
}

impl Prompt {
    pub fn new(keyboard: &Keyboard) -> Self {
        let content = gtk::Box::new(Orientation::Vertical, 12);
        content.set_valign(gtk::Align::Center);
        content.set_margin_start(24);
        content.set_margin_end(24);
        content.set_margin_top(24);
        content.set_margin_bottom(24);
        let page = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&content)
            .build();
        let name = heading(&keyboard.name);
        page.add_css_class("pairing");
        name.add_css_class("title-1");
        let id = text(&keyboard.id);
        let digits = gtk::Label::new(None);
        digits.add_css_class("passkey");
        digits.set_visible(false);
        let count = text("");
        count.set_visible(false);
        let instruction = text(if keyboard.link == Link::Available {
            "Waiting for the pairing code…"
        } else {
            "Connecting…"
        });
        for label in [&name, &id, &digits, &instruction, &count] {
            label.set_xalign(0.5);
            label.set_justify(gtk::Justification::Center);
            content.append(label);
        }
        let cancel = gtk::Button::with_mnemonic("_Cancel");
        cancel.set_halign(gtk::Align::Center);
        cancel.set_margin_top(10);
        content.append(&cancel);
        Self {
            page,
            cancel,
            digits,
            instruction,
            count,
        }
    }

    pub fn display(&self, code: Option<Passkey>) {
        self.digits.set_visible(code.is_some());
        self.count
            .set_visible(code.as_ref().and_then(Passkey::entered).is_some());
        if let Some(code) = code {
            self.digits.set_text(code.digits());
            self.instruction
                .set_text("Type all six digits on the keyboard and press Enter.");
            if let Some(entered) = code.entered() {
                self.count
                    .set_text(&format!("{entered} of 6 digits entered"));
            }
        } else {
            self.digits.set_text("");
            self.count.set_text("");
            self.instruction.set_text("Checking the connection…");
        }
    }
}
