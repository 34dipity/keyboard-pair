use super::View;
use gtk::prelude::*;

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
