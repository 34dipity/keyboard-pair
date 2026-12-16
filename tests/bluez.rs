#[path = "bluez/pairing.rs"]
mod pairing;
mod support;

use keyboard_pair::{bluez::Bluez, devices::Link};
use support::{devices, inventory, run};

#[test]
fn interrupt_stops_only_the_active_scan() {
    use std::cell::RefCell;
    use std::process::{Command, Stdio};
    use std::rc::Rc;
    run(async |bus| {
        let service = bus.bluez();
        let history = Rc::new(RefCell::new(Vec::new()));
        let calls = history.clone();
        let (start, started) = futures::channel::oneshot::channel();
        let start = RefCell::new(Some(start));
        support::serve(
            &service,
            support::ADAPTER,
            "org.bluez.Adapter1",
            "<method name='StartDiscovery'/><method name='StopDiscovery'/>",
            move |method, _, reply| {
                calls.borrow_mut().push(method.to_owned());
                reply.return_value(None);
                if let Some(sender) = start.borrow_mut().take() {
                    sender.send(()).unwrap();
                }
            },
        );
        inventory(&service, || devices(false, false));
        let child = bus
            .command()
            .args(["scan", "3"])
            .stderr(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        started.await.unwrap();
        let signal = Command::new("kill")
            .args(["-INT", &child.id().to_string()])
            .status()
            .unwrap();
        assert!(signal.success());
        let output = gio::spawn_blocking(move || child.wait_with_output().unwrap())
            .await
            .unwrap();
        assert_eq!(&history.borrow()[1..], ["StopDiscovery"]);
        assert_eq!(output.status.code(), Some(130));
        assert!(output.stdout.is_empty());
    });
}

#[test]
fn terminal_scan_lists_each_keyboard_once_and_stops_discovery() {
    run(async |bus| {
        let service = bus.bluez();
        let trace = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let actions = trace.clone();
        support::serve(
            &service,
            support::ADAPTER,
            "org.bluez.Adapter1",
            "<method name='StartDiscovery'/><method name='StopDiscovery'/>",
            move |method, _, request| {
                actions.borrow_mut().push(method.to_owned());
                request.return_value(None);
            },
        );
        inventory(&service, || devices(false, false));
        let mut command = bus.command();
        let output = gio::spawn_blocking(move || command.args(["scan", "1"]).output().unwrap())
            .await
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.stdout, b"REALFORCE_1    hci0/4455    Available\n");
        assert_eq!(*trace.borrow(), ["StartDiscovery", "StopDiscovery"]);
    });
}

#[test]
fn reports_disabled_and_missing_adapters_before_waiting() {
    use gio::glib::{prelude::*, variant::ObjectPath};
    use std::collections::BTreeMap;
    run(async |bus| {
        let service = bus.bluez();
        let present = std::rc::Rc::new(std::cell::Cell::new(false));
        let flag = present.clone();
        inventory(&service, move || {
            let mut radios = BTreeMap::new();
            if flag.get() {
                let off = BTreeMap::from([("Powered", false.to_variant())]);
                radios.insert(
                    ObjectPath::try_from(support::ADAPTER).unwrap(),
                    BTreeMap::from([("org.bluez.Adapter1", off)]),
                );
            }
            (radios,).to_variant()
        });
        let client = Bluez::on(bus.connection()).await.unwrap();
        for (exists, text) in [(false, "No Bluetooth adapter"), (true, "Turn on Bluetooth")] {
            present.set(exists);
            let error = client
                .scan(std::future::ready(()), |_| Ok(false))
                .await
                .unwrap_err();
            assert!(error.to_string().contains(text));
        }
    });
}

#[test]
fn updates_from_signals_without_reprinting_unchanged_rows() {
    use gio::glib::prelude::*;
    use std::collections::BTreeMap;
    run(async |bus| {
        let service = bus.bluez();
        support::adapter(&service);
        let connected = std::rc::Rc::new(std::cell::Cell::new(false));
        let state = connected.clone();
        inventory(&service, move || devices(true, state.get()));
        let client = Bluez::on(bus.connection()).await.unwrap();
        let mut links = Vec::new();
        let deadline = gio::glib::timeout_future(std::time::Duration::from_secs(2));
        client
            .scan(deadline, |view| {
                links.push(view.keyboards[0].link);
                if links.len() == 1 {
                    connected.set(true);
                    let changed = BTreeMap::from([("Connected", true.to_variant())]);
                    let args = ("org.bluez.Device1", changed, Vec::<String>::new()).to_variant();
                    for _ in 0..3 {
                        service
                            .emit_signal(
                                None,
                                support::DEVICE,
                                "org.freedesktop.DBus.Properties",
                                "PropertiesChanged",
                                Some(&args),
                            )
                            .unwrap();
                    }
                }
                Ok(false)
            })
            .await
            .unwrap();
        assert_eq!(links, [Link::Saved, Link::Connected]);
    });
}

#[test]
fn scans_until_selection_and_stops_only_its_session() {
    run(async |bus| {
        let service = bus.bluez();
        let calls = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen = calls.clone();
        support::serve(
            &service,
            support::ADAPTER,
            "org.bluez.Adapter1",
            "<method name='StartDiscovery'/><method name='StopDiscovery'/>",
            move |method, _, request| {
                seen.borrow_mut().push(method.to_owned());
                request.return_value(None);
            },
        );
        inventory(&service, || devices(false, false));
        let client = Bluez::on(bus.connection()).await.unwrap();
        let mut names = Vec::new();
        client
            .scan(std::future::pending(), |state| {
                names.push(state.keyboards[0].name.clone());
                Ok(true)
            })
            .await
            .unwrap();
        assert_eq!(names, ["REALFORCE_1"]);
        assert_eq!(*calls.borrow(), ["StartDiscovery", "StopDiscovery"]);
    });
}

#[test]
fn reconnects_saved_keyboards_and_leaves_active_connections_alone() {
    run(async |bus| {
        let service = bus.bluez();
        let calls = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = calls.clone();
        inventory(&service, move || devices(true, count.get() > 0));
        let attempts = calls.clone();
        support::serve(
            &service,
            support::DEVICE,
            "org.bluez.Device1",
            "<method name='Connect'/>",
            move |_, _, request| {
                attempts.set(attempts.get() + 1);
                request.return_value(None);
            },
        );
        let client = Bluez::on(bus.connection()).await.unwrap();
        let saved = client.inventory().await.unwrap().keyboards.remove(0);
        let connected = client.connect(&saved).await.unwrap();
        assert_eq!(connected.link, Link::Connected);
        assert_eq!(client.connect(&saved).await.unwrap(), connected);
        assert_eq!(calls.get(), 1);
    });
}

#[test]
fn status_without_a_display_reads_the_existing_connection() {
    run(async |bus| {
        let service = bus.bluez();
        inventory(&service, || devices(true, true));
        let mut command = bus.command();
        let output = gio::spawn_blocking(move || command.arg("status").output().unwrap())
            .await
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, b"REALFORCE_1    hci0/4455    Connected\n");
        assert!(output.stderr.is_empty());
    });
}

#[test]
fn reads_keyboards_on_a_private_bus() {
    run(async |bus| {
        let service = bus.bluez();
        inventory(&service, || devices(true, true));
        let client = Bluez::on(bus.connection()).await.unwrap();
        let state = client.inventory().await.unwrap();
        assert_eq!(state.keyboards.len(), 1);
        assert_eq!(state.keyboards[0].name, "REALFORCE_1");
        assert_eq!(state.keyboards[0].link, Link::Connected);
    });
}
