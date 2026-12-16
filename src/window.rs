use gtk::{Orientation, prelude::*};

pub const APP_ID: &str = "local.keyboardpair.KeyboardPairing";

pub fn launch() -> Result<(), gio::glib::BoolError> {
    gtk::init()?;
    let app = gtk::Application::builder().application_id(APP_ID).build();
    app.connect_activate(|app| {
        if let Some(existing) = app.active_window() {
            existing.present();
            return;
        }
        let view = View::new();
        view.window.set_application(Some(app));
        view.window.present();
    });
    app.run_with_args(&["keyboard-pair"]);
    Ok(())
}

struct View {
    window: gtk::Window,
    title: gtk::Label,
    scan: gtk::Button,
    guide: gtk::Label,
}

fn text(value: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(value)
        .xalign(0.)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .build()
}

fn heading(value: &str) -> gtk::Label {
    let title = text(value);
    title.set_accessible_role(gtk::AccessibleRole::Heading);
    title
}

impl View {
    fn new() -> Self {
        let view = Self {
            window: gtk::Window::builder()
                .title("Keyboard Pairing")
                .icon_name(APP_ID)
                .default_width(508)
                .default_height(440)
                .build(),
            title: heading("Bluetooth Keyboards"),
            scan: gtk::Button::with_mnemonic("_Scan"),
            guide: text(
                "Press Fn+P, then hold Fn and press a free slot number from 1 to 4.\nPress Fn+5 to return to USB.",
            ),
        };
        let page = gtk::Box::new(Orientation::Vertical, 18);
        page.set_margin_start(24);
        page.set_margin_end(24);
        page.set_margin_top(24);
        page.set_margin_bottom(24);
        let header = gtk::Box::new(Orientation::Horizontal, 16);
        view.title.set_hexpand(true);
        view.title.add_css_class("title-1");
        header.append(&view.title);
        view.scan.set_valign(gtk::Align::Center);
        header.append(&view.scan);
        page.append(&header);
        let help = gtk::Box::new(Orientation::Vertical, 8);
        let keyboard = heading("REALFORCE R3");
        keyboard.add_css_class("heading");
        help.append(&keyboard);
        help.append(&view.guide);
        page.append(&help);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&page)
            .build();
        view.window.set_child(Some(&scroll));
        view
    }
}

#[cfg(test)]
mod tests;
