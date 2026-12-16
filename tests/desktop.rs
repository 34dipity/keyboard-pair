use gio::glib;
use keyboard_pair::window::APP_ID;

#[test]
fn the_icon_scales_from_a_small_menu_to_the_launcher() {
    for size in [16, 32, 64, 128] {
        let path = format!("data/{APP_ID}.svg");
        let icon = gtk::gdk_pixbuf::Pixbuf::from_file_at_scale(path, size, size, true)
            .expect("missing or invalid icon");
        assert_eq!((icon.width(), icon.height()), (size, size));
        assert!(icon.has_alpha());
        let pixels = icon.read_pixel_bytes();
        let (rgba, extra) = pixels.as_chunks::<4>();
        assert!(extra.is_empty());
        assert!(rgba.iter().any(|p| p[3] == 0));
        assert!(rgba.iter().any(|p| p[3] == 255));
    }
}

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
