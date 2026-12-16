use gio::glib::{self, Variant, prelude::*, variant::ObjectPath};
use gio::{DBusCallFlags, DBusConnection, DBusConnectionFlags, DBusMethodInvocation, DBusNodeInfo};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

pub const ADAPTER: &str = "/org/bluez/hci0";
pub const DEVICE: &str = "/org/bluez/hci0/dev_00_11_22_33_44_55";

pub struct Bus {
    daemon: Child,
    address: String,
}

impl Bus {
    pub fn terminal(&self, name: &str) -> Command {
        let mut command = Command::new("timeout");
        command
            .env("DBUS_SYSTEM_BUS_ADDRESS", self.address.trim())
            .env("SHELL", "/bin/sh")
            .env("KEYBOARD_PAIR", env!("CARGO_BIN_EXE_keyboard-pair"))
            .env("KEYBOARD_NAME", name)
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .args([
                "--kill-after=1s",
                "6s",
                "script",
                "-qefc",
                r#"exec "$KEYBOARD_PAIR" pair "$KEYBOARD_NAME""#,
                "/dev/null",
            ]);
        command
    }

    pub fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_keyboard-pair"));
        command
            .env("DBUS_SYSTEM_BUS_ADDRESS", self.address.trim())
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY");
        command
    }

    pub fn start() -> Self {
        let mut daemon = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        assert!(address.starts_with("unix:"));
        Self { daemon, address }
    }

    pub fn connection(&self) -> DBusConnection {
        DBusConnection::for_address_sync(
            self.address.trim(),
            DBusConnectionFlags::AUTHENTICATION_CLIENT
                | DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
            None,
            None::<&gio::Cancellable>,
        )
        .unwrap()
    }

    pub fn replace_bluez(&self, service: &DBusConnection) -> DBusConnection {
        let result = service
            .call_sync(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "ReleaseName",
                Some(&("org.bluez",).to_variant()),
                None,
                DBusCallFlags::NONE,
                3000,
                None::<&gio::Cancellable>,
            )
            .unwrap();
        assert_eq!(result.get::<(u32,)>(), Some((1,)));
        self.bluez()
    }

    pub fn gui(&self) -> Command {
        let mut command = self.command();
        command
            .arg("gui")
            .env("DISPLAY", std::env::var_os("DISPLAY").unwrap())
            .env("GDK_BACKEND", "x11")
            .env("GTK_A11Y", "atspi")
            .env("AT_SPI_BUS_ADDRESS", self.address.trim())
            .env("DBUS_SESSION_BUS_ADDRESS", "invalid:")
            .env("GIO_USE_VFS", "local");
        command
    }

    pub fn bluez(&self) -> DBusConnection {
        self.service("org.bluez")
    }

    pub fn service(&self, name: &str) -> DBusConnection {
        let conn = self.connection();
        let reply = conn
            .call_sync(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "RequestName",
                Some(&(name, 4_u32).to_variant()),
                None,
                DBusCallFlags::NONE,
                3000,
                None::<&gio::Cancellable>,
            )
            .unwrap();
        assert_eq!(reply.get::<(u32,)>(), Some((1,)));
        conn
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        self.daemon.kill().unwrap();
        self.daemon.wait().unwrap();
    }
}

pub fn run(test: impl AsyncFnOnce(&Bus)) {
    let bus = Bus::start();
    glib::MainContext::new().block_on(test(&bus));
}

pub fn serve(
    conn: &DBusConnection,
    path: &str,
    interface: &str,
    methods: &str,
    handle: impl Fn(&str, Variant, DBusMethodInvocation) + 'static,
) {
    let xml = format!("<node><interface name='{interface}'>{methods}</interface></node>");
    let info = DBusNodeInfo::for_xml(&xml)
        .unwrap()
        .lookup_interface(interface)
        .unwrap();
    conn.register_object(path, &info)
        .method_call(move |_, _, _, _, method, args, request| handle(method, args, request))
        .build()
        .unwrap();
}

pub fn adapter(conn: &DBusConnection) {
    serve(
        conn,
        ADAPTER,
        "org.bluez.Adapter1",
        "<method name='StartDiscovery'/><method name='StopDiscovery'/>",
        |_, _, request| request.return_value(None),
    );
}

pub fn inventory(conn: &DBusConnection, snapshot: impl Fn() -> Variant + 'static) {
    serve(
        conn,
        "/",
        "org.freedesktop.DBus.ObjectManager",
        "<method name='GetManagedObjects'><arg type='a{oa{sa{sv}}}' direction='out'/></method>",
        move |_, _, request| request.return_value(Some(&snapshot())),
    );
}

pub fn empty_inventory() -> Variant {
    let adapter = ObjectPath::try_from(ADAPTER).unwrap();
    let properties = BTreeMap::from([("Powered", true.to_variant())]);
    (BTreeMap::from([(
        adapter,
        BTreeMap::from([("org.bluez.Adapter1", properties)]),
    )]),)
        .to_variant()
}

pub fn devices(paired: bool, connected: bool) -> Variant {
    devices_named("REALFORCE_1", paired, connected)
}

pub fn devices_named(name: &str, paired: bool, connected: bool) -> Variant {
    let adapter = BTreeMap::from([("Powered", true.to_variant())]);
    let keyboard = keyboard_properties(name, paired, connected);
    let objects = BTreeMap::from([
        (
            ObjectPath::try_from(ADAPTER).unwrap(),
            BTreeMap::from([("org.bluez.Adapter1", adapter)]),
        ),
        (
            ObjectPath::try_from(DEVICE).unwrap(),
            BTreeMap::from([("org.bluez.Device1", keyboard)]),
        ),
    ]);
    (objects,).to_variant()
}

pub fn keyboard_properties(
    name: &str,
    paired: bool,
    connected: bool,
) -> BTreeMap<&'static str, Variant> {
    BTreeMap::from([
        ("Name", name.to_variant()),
        ("Appearance", 0x03c1_u16.to_variant()),
        ("Paired", paired.to_variant()),
        ("Connected", connected.to_variant()),
    ])
}
