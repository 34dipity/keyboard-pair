use gio::glib;
use keyboard_pair::window::APP_ID;
use std::{path::PathBuf, process::Command};

struct Staging(PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

fn desktop_session() -> Command {
    let mut session = Command::new("dbus-run-session");
    session.arg("--config-file=tests/desktop-session.conf");
    session
}

#[test]
fn menu_tests_ignore_desktop_services_from_the_host() {
    let root = Staging(glib::mkdtemp(std::env::temp_dir().join("pairing bus XXXXXX")).unwrap());
    let services = root.0.join("dbus-1/services");
    std::fs::create_dir_all(&services).unwrap();
    let service = "org.example.HostService";
    std::fs::write(
        services.join(format!("{service}.service")),
        format!("[D-BUS Service]\nName={service}\nExec=/bin/false\n"),
    )
    .unwrap();
    let names = desktop_session()
        .env("XDG_DATA_HOME", &root.0)
        .args([
            "--",
            "gdbus",
            "call",
            "--session",
            "--dest",
            "org.freedesktop.DBus",
            "--object-path",
            "/org/freedesktop/DBus",
            "--method",
            "org.freedesktop.DBus.ListActivatableNames",
        ])
        .output()
        .unwrap();
    assert!(names.status.success(), "{names:?}");
    assert!(!String::from_utf8(names.stdout).unwrap().contains(service));
}

#[test]
fn staged_installation_resolves_the_same_executable_from_the_menu() {
    let root = Staging(glib::mkdtemp(std::env::temp_dir().join("pairing test XXXXXX")).unwrap());
    let bin = root.0.join("local bin");
    let data = root.0.join("app data");
    let binary = bin.join("keyboard-pair");
    let desktop = data.join(format!("applications/{APP_ID}.desktop"));
    let install = |source: &str| {
        Command::new("just")
            .args(["--justfile", "justfile", "_install", source])
            .arg(&bin)
            .arg(&data)
            .output()
            .unwrap()
    };
    let result = install(env!("CARGO_BIN_EXE_keyboard-pair"));
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(
        Command::new(&binary)
            .arg("--help")
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(
        Command::new("desktop-file-validate")
            .arg(&desktop)
            .status()
            .unwrap()
            .success()
    );
    let entry = glib::KeyFile::new();
    entry
        .load_from_file(&desktop, glib::KeyFileFlags::NONE)
        .unwrap();
    let exec = entry.string("Desktop Entry", "Exec").unwrap();
    assert_eq!(
        glib::shell_parse_argv(&exec).unwrap(),
        [binary.into_os_string(), "gui".into()]
    );
    assert!(
        data.join(format!("icons/hicolor/scalable/apps/{APP_ID}.svg"))
            .is_file()
    );
    assert!(!install("target/no-such-executable").status.success());
    let launch = desktop_session()
        .args([
            "--",
            "xvfb-run",
            "-a",
            "-e",
            "/dev/stderr",
            "just",
            "_launch",
        ])
        .env("XDG_DATA_HOME", data)
        .env("GDK_BACKEND", "x11")
        .env("DBUS_SYSTEM_BUS_ADDRESS", "invalid:")
        .output()
        .unwrap();
    assert!(launch.status.success(), "{launch:?}");
    assert!(
        String::from_utf8_lossy(&launch.stdout)
            .lines()
            .any(|s| s == "Keyboard Pairing")
    );
}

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
