mod prompt;
mod session;
pub use session::open;

use crate::devices::{Keyboard, Link};
use gio::glib::variant::ObjectPath;
use gtk::{Orientation, prelude::*};
use std::cell::RefCell;

pub const APP_ID: &str = "local.keyboardpair.KeyboardPairing";

pub fn launch() -> Result<(), gio::glib::BoolError> {
    gtk::init()?;
    let app = gtk::Application::builder().application_id(APP_ID).build();
    app.connect_activate(|app| {
        if let Some(existing) = app.active_window() {
            existing.present();
            return;
        }
        open(Some(app), crate::bluez::Bluez::system);
    });
    app.run_with_args(&["keyboard-pair"]);
    Ok(())
}

struct View {
    window: gtk::Window,
    browse: gtk::ScrolledWindow,
    title: gtk::Label,
    scan: gtk::Button,
    status: gtk::Label,
    list: gtk::ListBox,
    visible: RefCell<Option<Vec<Keyboard>>>,
    actions: RefCell<Vec<(ObjectPath, gtk::Button)>>,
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

fn action_row(page: &gtk::ScrolledWindow) -> gtk::Box {
    let row = gtk::Box::new(Orientation::Horizontal, 12);
    page.hadjustment()
        .bind_property("page-size", &row, "orientation")
        .transform_to(|_, width: f64| {
            Some(if width < 464.0 {
                Orientation::Vertical
            } else {
                Orientation::Horizontal
            })
        })
        .sync_create()
        .build();
    row
}

impl View {
    fn new() -> Self {
        static STYLE: std::sync::Once = std::sync::Once::new();
        let view = Self {
            browse: gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .build(),
            window: gtk::Window::builder()
                .title("Keyboard Pairing")
                .icon_name(APP_ID)
                .default_width(508)
                .default_height(440)
                .build(),
            title: heading("Bluetooth Keyboards"),
            scan: gtk::Button::with_mnemonic("_Scan"),
            status: text(""),
            visible: RefCell::default(),
            actions: RefCell::default(),
            list: gtk::ListBox::builder()
                .selection_mode(gtk::SelectionMode::None)
                .build(),
            guide: text(
                "Press Fn+P, then hold Fn and press a free slot number from 1 to 4.\nPress Fn+5 to return to USB.",
            ),
        };
        STYLE.call_once(|| {
            let provider = gtk::CssProvider::new();
            provider.load_from_string(include_str!("../data/pairing.css"));
            gtk::style_context_add_provider_for_display(
                &gtk::prelude::WidgetExt::display(&view.window),
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        });
        view.browse.add_css_class("pairing");
        view.scan.add_css_class("primary");
        let page = gtk::Box::new(Orientation::Vertical, 18);
        page.set_margin_start(24);
        page.set_margin_end(24);
        page.set_margin_top(24);
        page.set_margin_bottom(24);
        let header = action_row(&view.browse);
        view.title.set_hexpand(true);
        view.title.add_css_class("title-1");
        header.append(&view.title);
        view.scan.set_valign(gtk::Align::Center);
        header.append(&view.scan);
        page.append(&header);
        page.append(&view.status);
        page.append(&view.list);
        view.render(&[], |_| {});
        let help = gtk::Box::new(Orientation::Vertical, 8);
        let keyboard = heading("REALFORCE R3");
        keyboard.add_css_class("heading");
        help.append(&keyboard);
        help.append(&view.guide);
        page.append(&help);
        view.browse.set_child(Some(&page));
        view.window.set_child(Some(&view.browse));
        view
    }

    fn message(&self, value: &str) {
        self.status.set_text(value);
        self.status.set_visible(!value.is_empty());
    }

    fn render(&self, keyboards: &[Keyboard], select: impl Fn(Keyboard) + Clone + 'static) {
        let focused = self
            .actions
            .take()
            .into_iter()
            .find_map(|(path, button)| button.is_focus().then_some(path));
        let mut actions = Vec::new();
        self.list.remove_all();
        self.list.set_visible(!keyboards.is_empty());
        self.message(if keyboards.is_empty() {
            "Put the keyboard in pairing mode and select Scan."
        } else {
            ""
        });
        for keyboard in keyboards {
            let row = gtk::ListBoxRow::builder()
                .activatable(false)
                .selectable(false)
                .focusable(false)
                .build();
            let line = action_row(&self.browse);
            let info = gtk::Box::new(Orientation::Vertical, 5);
            info.set_hexpand(true);
            let name = text(&keyboard.name);
            name.add_css_class("heading");
            info.append(&name);
            info.append(&text(&format!("{}    {}", keyboard.id, keyboard.summary())));
            line.append(&info);
            let action = match keyboard.link {
                Link::Available => Some("Pair"),
                Link::Saved => Some("Connect"),
                Link::Blocked | Link::Disabled | Link::Connected => None,
            };
            if let Some(action) = action {
                let button = gtk::Button::with_label(action);
                button.set_valign(gtk::Align::Center);
                let label = format!("{action} {} {}", keyboard.name, keyboard.id);
                button.reset_relation(gtk::AccessibleRelation::LabelledBy);
                button.update_property(&[gtk::accessible::Property::Label(&label)]);
                let select = select.clone();
                let chosen = keyboard.clone();
                button.connect_clicked(move |_| select(chosen.clone()));
                line.append(&button);
                actions.push((keyboard.path.clone(), button));
            }
            row.set_child(Some(&line));
            self.list.append(&row);
        }
        if let Some(path) = focused {
            let target = actions
                .iter()
                .find(|(p, _)| *p == path)
                .map_or(&self.scan, |(_, button)| button);
            target.grab_focus();
        }
        self.actions.replace(actions);
    }
}

#[cfg(test)]
mod tests;
