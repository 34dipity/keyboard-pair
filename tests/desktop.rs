use gio::glib;
use keyboard_pair::window::APP_ID;

#[test]
fn desktop_entry_opens_the_window_without_a_terminal() {
    let entry = glib::KeyFile::new();
    let group = "Desktop Entry";
    let path = format!("data/{APP_ID}.desktop");
    entry
        .load_from_file(&path, glib::KeyFileFlags::NONE)
        .expect("missing desktop entry");
    assert_eq!(entry.string(group, "Type").unwrap(), "Application");
    assert_eq!(entry.string(group, "Name").unwrap(), "Keyboard Pairing");
    assert_eq!(entry.string(group, "Exec").unwrap(), "keyboard-pair gui");
    assert_eq!(entry.string(group, "Icon").unwrap(), APP_ID);
    assert!(!entry.boolean(group, "Terminal").unwrap());
    let keywords = entry.string(group, "Keywords").unwrap();
    for key in ["Bluetooth", "REALFORCE", "R3", "PIN"] {
        assert!(keywords.split(';').any(|k| k == key), "{key}");
    }
    assert!(
        std::process::Command::new("desktop-file-validate")
            .arg(path)
            .status()
            .unwrap()
            .success()
    );
}
