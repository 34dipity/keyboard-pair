use super::View;
use gtk::prelude::*;

#[gtk::test]
fn legacy_prompt_shows_the_code_without_a_fictitious_entry_count() {
    let view = View::new();
    let prompt = Prompt::new(&keyboard(1, Link::Available));
    view.window.set_child(Some(&prompt.page));
    view.window.present();
    prompt.display(Passkey::pin("023400"));
    let labels: Vec<_> = descendants(&prompt.page)
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Label>().ok())
        .filter(|l| l.is_visible())
        .map(|l| l.text())
        .collect();
    assert!(labels.iter().any(|l| l == "023400"));
    assert!(
        !labels.iter().any(|l| l.contains("digits entered")),
        "false progress"
    );
    view.window.destroy();
}

#[gtk::test]
async fn enlarged_desktop_text_keeps_every_digit_inside_a_narrow_window() {
    check_large_text("Sans 18", Link::Available, "large", 360).await;
    check_large_text("DejaVu Sans 18", Link::Saved, "wide-font", 360).await;
    check_large_text("DejaVu Sans 18", Link::Saved, "medium", 420).await;
    check_large_text("DejaVu Sans 18", Link::Saved, "inline", 464).await;
}

async fn check_large_text(font_name: &str, link: Link, preview: &str, requested: i32) {
    let view = View::new();
    let settings = gtk::Settings::default().unwrap();
    let old = settings.gtk_font_name();
    settings.set_gtk_font_name(Some(font_name));
    let target = keyboard(1, link);
    view.render(std::slice::from_ref(&target), |_| {});
    view.window.set_default_size(requested, 500);
    view.window.present();
    painted(&view.window, &format!("{preview}-list")).await;
    let title_lines = view.title.layout().line_count();
    let title = view.title.compute_bounds(&view.window).unwrap();
    let button = view.scan.compute_bounds(&view.window).unwrap();
    let name_lines = descendants(&view.list)
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Label>().ok())
        .find(|l| l.text() == target.name)
        .unwrap()
        .layout()
        .line_count();
    let prompt = Prompt::new(&target);
    view.window.set_child(Some(&prompt.page));
    prompt.display(Passkey::number(21743, 2));
    painted(&view.window, &format!("{preview}-code")).await;
    let digits = descendants(&prompt.page)
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Label>().ok())
        .find(|l| l.text() == "021743")
        .unwrap();
    let width = view.window.width();
    let actual = digits.layout().pixel_size().0;
    let allocated = digits.width();
    let code = font(&digits);
    let lines = digits.layout().line_count();
    view.window.destroy();
    settings.set_gtk_font_name(old.as_deref());
    assert!(title_lines <= 2, "Title split into {title_lines} lines");
    assert_eq!(name_lines, 1, "Slot split into {name_lines} lines");
    assert!(width <= requested, "Window grew to {width}");
    if requested == 464 {
        assert!(
            button.x() >= title.x() + title.width(),
            "Scan should fit beside the heading"
        );
    } else {
        assert!(
            button.y() >= title.y() + title.height(),
            "Scan should fit below the heading"
        );
    }
    assert_eq!(lines, 1);
    assert!(actual <= allocated, "Digits take {actual} of {allocated}");
    assert!(code >= 32 * gtk::pango::SCALE);
}

#[gtk::test]
fn preserve_focus_by_device_and_return_to_scan_if_the_action_disappears() {
    let view = View::new();
    let first = keyboard(1, Link::Available);
    let second = keyboard(2, Link::Saved);
    view.render(&[first.clone(), second.clone()], |_| {});
    view.window.present();
    assert!(view.scan.grab_focus());
    assert!(view.window.child_focus(gtk::DirectionType::TabForward));
    let action = |i| {
        descendants(&view.list.row_at_index(i).unwrap())
            .into_iter()
            .find_map(|w| w.downcast::<gtk::Button>().ok())
            .unwrap()
    };
    assert!(action(0).is_focus(), "Tab must reach the first keyboard");
    assert!(view.window.child_focus(gtk::DirectionType::TabForward));
    assert!(action(1).is_focus());
    view.render(&[second, first], |_| {});
    assert!(action(0).is_focus(), "focus must follow the device");
    view.render(&[keyboard(2, Link::Connected)], |_| {});
    assert!(view.scan.is_focus());
    view.window.destroy();
}

fn monochrome(styles: &str) -> bool {
    styles
        .split('}')
        .filter(|part| !part.trim().is_empty())
        .all(|rule| {
            let Some((_, body)) = rule.split_once('{') else {
                return false;
            };
            body.split(';')
                .filter(|s| !s.trim().is_empty())
                .all(|declaration| {
                    let Some((key, value)) = declaration.trim().split_once(':') else {
                        return false;
                    };
                    matches!(
                        (key.trim(), value.trim()),
                        (
                            "color" | "background-color" | "border-color" | "outline-color",
                            "black" | "white",
                        ) | (
                            "background-image" | "box-shadow" | "text-shadow" | "transition",
                            "none",
                        ) | ("opacity", "1")
                            | (
                                "font-size"
                                    | "font-family"
                                    | "font-weight"
                                    | "letter-spacing"
                                    | "border-width"
                                    | "border-radius"
                                    | "border-style"
                                    | "padding"
                                    | "margin"
                                    | "min-width"
                                    | "min-height"
                                    | "outline-style"
                                    | "outline-offset"
                                    | "outline-width"
                                    | "text-decoration-line",
                                _,
                            )
                    )
                })
        })
}

#[test]
fn restrict_styles_to_solid_black_and_white() {
    assert!(monochrome(
        "label { color: white; background-color: black; }"
    ));
    for bad in [
        "color: gray",
        "background-color: rgba(0,0,0,.1)",
        "color: red",
        "border-color: #444",
        "background-image: linear-gradient(black,white)",
        "opacity: 0.5",
        "box-shadow: 1px 0 black",
        "filter: blur(2px)",
        "mix-blend-mode: screen",
    ] {
        assert!(!monochrome(&format!("button:focus {{ {bad}; }}")));
    }
    assert!(monochrome(include_str!("../../data/pairing.css")));
}

use super::prompt::Prompt;
use crate::passkey::Passkey;

async fn painted(window: &gtk::Window, name: &str) {
    use gio::glib;
    use std::{cell::Cell, time::Duration};
    let (ready, wait) = futures::channel::oneshot::channel();
    let sender = Cell::new(Some(ready));
    let drawing = Cell::new(false);
    window.add_tick_callback(move |_, _| {
        if drawing.replace(true) {
            let _ = sender.take().unwrap().send(());
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
    glib::future_with_timeout(Duration::from_secs(3), wait)
        .await
        .unwrap()
        .unwrap();
    if let Some(dir) = std::env::var_os("KEYBOARD_PAIR_SCREENSHOTS") {
        let frame = gtk::WidgetPaintable::new(Some(window));
        let snapshot = gtk::Snapshot::new();
        frame.snapshot(
            &snapshot,
            f64::from(window.width()),
            f64::from(window.height()),
        );
        let node = snapshot.to_node().unwrap();
        let texture = window.renderer().unwrap().render_texture(&node, None);
        texture
            .save_to_png(std::path::Path::new(&dir).join(format!("{name}.png")))
            .unwrap();
    }
}

fn font(widget: &gtk::Label) -> i32 {
    widget.pango_context().font_description().unwrap().size()
}

#[gtk::test]
async fn appearance_keeps_the_code_prominent_and_readable_at_two_widths() {
    let mut colors = Vec::new();
    let mut sizes = Vec::new();
    for width in [508, 360] {
        let view = View::new();
        let target = keyboard(1, Link::Available);
        let mut travel = keyboard(2, Link::Saved);
        travel.name = "Travel Keyboard".into();
        view.render(&[target.clone(), travel], |_| {});
        view.window.set_default_size(width, 440);
        view.window.present();
        painted(&view.window, &format!("devices-{width}")).await;
        assert!(view.window.width() <= width);
        colors.push((view.title.color(), gtk::gdk::RGBA::BLACK));
        colors.push((view.scan.color(), gtk::gdk::RGBA::WHITE));
        let panel = Prompt::new(&target);
        view.window.set_child(Some(&panel.page));
        panel.display(Passkey::number(21743, 2));
        painted(&view.window, &format!("passkey-{width}")).await;
        let digits = descendants(&panel.page)
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Label>().ok())
            .find(|l| l.text() == "021743")
            .unwrap();
        assert_eq!(digits.layout().line_count(), 1);
        assert!(!digits.layout().is_ellipsized());
        assert!(digits.layout().pixel_size().0 <= digits.width());
        sizes.push((font(&digits), font(&view.guide)));
        colors.push((digits.color(), gtk::gdk::RGBA::WHITE));
        assert!(view.window.width() <= width);
        view.window.destroy();
    }
    for (code, body) in sizes {
        assert!(code >= body * 2, "Code font {code} vs body {body}");
    }
    for (actual, expected) in colors {
        assert_eq!(actual, expected);
    }
}

#[gtk::test]
fn empty_list_offers_a_way_to_find_keyboards() {
    let view = View::new();
    view.window.present();
    assert!(!view.list.is_visible());
    assert!(view.status.text().contains("Scan"));
    assert!(view.status.is_visible());
    view.render(&[keyboard(1, Link::Connected)], |_| {});
    assert!(view.list.is_visible());
    assert!(view.status.text().is_empty());
    view.window.destroy();
}

use crate::devices::{Keyboard, Link};

fn keyboard(slot: u8, link: Link) -> Keyboard {
    Keyboard {
        advertised: None,
        path: gio::glib::variant::ObjectPath::try_from(format!(
            "/org/bluez/hci0/dev_00_11_22_33_44_0{slot}"
        ))
        .unwrap(),
        id: format!("hci0/440{slot}"),
        name: format!("REALFORCE_{slot}"),
        battery: Some(57),
        link,
    }
}

fn descendants(outer: &impl IsA<gtk::Widget>) -> Vec<gtk::Widget> {
    let mut nodes = Vec::new();
    let mut next = outer.first_child();
    while let Some(node) = next {
        next = node.next_sibling();
        nodes.push(node.clone());
        nodes.extend(descendants(&node));
    }
    nodes
}

#[gtk::test]
fn keyboard_actions_expose_their_full_accessible_labels() {
    let view = View::new();
    view.render(
        &[keyboard(1, Link::Available), keyboard(2, Link::Saved)],
        |_| {},
    );
    view.window.present();
    for (_, button) in view.actions.borrow().iter() {
        assert!(gtk::test_accessible_has_property(
            button,
            gtk::AccessibleProperty::Label
        ));
        assert!(
            !gtk::test_accessible_has_relation(button, gtk::AccessibleRelation::LabelledBy),
            "The short button caption masks the keyboard name"
        );
    }
    view.window.destroy();
}

#[gtk::test]
fn render_the_identity_and_one_valid_action_per_eligible_device() {
    use std::{cell::RefCell, rc::Rc};
    let view = View::new();
    let rows = [
        keyboard(1, Link::Available),
        keyboard(2, Link::Saved),
        keyboard(3, Link::Blocked),
        keyboard(4, Link::Connected),
        keyboard(5, Link::Disabled),
    ];
    let selected = Rc::new(RefCell::new(Vec::new()));
    let calls = selected.clone();
    view.render(&rows, move |key| calls.borrow_mut().push(key));
    assert_eq!(view.list.selection_mode(), gtk::SelectionMode::None);
    for (index, keyboard) in rows.iter().enumerate() {
        let row = view.list.row_at_index(index as i32).unwrap();
        assert!(!row.is_activatable() && !row.is_selectable());
        let labels: Vec<_> = descendants(&row)
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Label>().ok())
            .map(|l| l.text().to_string())
            .collect();
        let summary = labels.join(" ");
        for value in [&keyboard.name, &keyboard.id, &keyboard.summary()] {
            assert!(summary.contains(value), "{summary}");
        }
        let buttons: Vec<_> = descendants(&row)
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Button>().ok())
            .collect();
        if index < 2 {
            assert_eq!(buttons.len(), 1);
            let action = ["Pair", "Connect"][index];
            assert_eq!(buttons[0].label().as_deref(), Some(action));
            assert!(buttons[0].is_sensitive() && buttons[0].is_focusable());
            buttons[0].emit_clicked();
        } else {
            assert!(buttons.is_empty());
        }
    }
    assert_eq!(*selected.borrow(), rows[..2]);
    view.window.destroy();
}

#[gtk::test]
fn open_a_resizable_window_with_a_scan_button_and_slot_instructions() {
    let view = View::new();
    assert_eq!(view.window.title().as_deref(), Some("Keyboard Pairing"));
    assert!(view.window.is_resizable());
    assert!(view.scan.is_sensitive());
    assert_eq!(view.scan.label().as_deref(), Some("_Scan"));
    assert!(view.scan.uses_underline());
    let instructions = view.guide.text();
    for key in ["Fn+P", "Fn", "1", "4", "Fn+5"] {
        assert!(instructions.contains(key));
    }
    assert!(view.guide.wraps());
    assert_eq!(view.title.accessible_role(), gtk::AccessibleRole::Heading);
    assert_eq!(view.title.text(), "Bluetooth Keyboards");
    assert!(view.window.child().is_some());
    view.window.destroy();
}
