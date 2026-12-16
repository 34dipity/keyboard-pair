use super::View;
use gtk::prelude::*;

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
fn render_the_identity_and_one_valid_action_per_eligible_device() {
    use std::{cell::RefCell, rc::Rc};
    let view = View::new();
    let rows = [
        keyboard(1, Link::Available),
        keyboard(2, Link::Saved),
        keyboard(3, Link::Blocked),
        keyboard(4, Link::Connected),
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
