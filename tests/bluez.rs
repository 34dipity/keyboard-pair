#[path = "bluez/accessibility.rs"]
mod accessibility;
#[path = "bluez/discovery.rs"]
mod discovery;
#[path = "bluez/pairing.rs"]
mod pairing;
mod support;
#[path = "bluez/window.rs"]
mod window;

use keyboard_pair::{bluez::Bluez, devices::Link};
use support::{devices, inventory, run};

#[test]
fn dropping_the_client_removes_the_connection_watcher() {
    use gio::glib::{prelude::*, signal::signal_has_handler_pending, subclass::SignalId};
    run(async |bus| {
        let _service = bus.bluez();
        let connection = bus.connection();
        let signal = SignalId::lookup("closed", connection.type_()).unwrap();
        let watching = || signal_has_handler_pending(&connection, signal, None, true);
        assert!(!watching());
        let client = Bluez::on(connection.clone()).await.unwrap();
        assert!(watching());
        drop(client);
        assert!(!watching());
    });
}

#[test]
fn bus_closure_stops_a_pending_scan() {
    run(async |bus| {
        let service = bus.bluez();
        support::adapter(&service);
        inventory(&service, || devices(false, false));
        let connection = bus.connection();
        let client = Bluez::on(connection.clone()).await.unwrap();
        let scan = client.scan(std::future::pending(), |_| {
            connection.close_sync(None::<&gio::Cancellable>).unwrap();
            Ok(false)
        });
        let outcome = gio::glib::future_with_timeout(std::time::Duration::from_secs(2), scan)
            .await
            .expect("Lost the bus while waiting for a scan result");
        assert!(
            matches!(outcome, Err(keyboard_pair::bluez::Error::ServiceLost)),
            "lost the bus while scanning: {outcome:?}"
        );
    });
}

#[test]
fn service_replacement_ends_discovery_and_requires_a_new_client() {
    use std::time::Duration;
    run(async |bus| {
        let service = bus.bluez();
        support::adapter(&service);
        inventory(&service, || devices(false, false));
        let client = Bluez::on(bus.connection()).await.unwrap();
        let mut replacement = None;
        let scan = client.scan(std::future::pending(), |_| {
            let new = bus.replace_bluez(&service);
            inventory(&new, || devices(true, true));
            replacement = Some(new);
            Ok(false)
        });
        let outcome = gio::glib::future_with_timeout(Duration::from_secs(2), scan)
            .await
            .expect("Service replacement must interrupt a scan");
        let error = outcome.expect_err("discovery kept waiting for the old service");
        assert!(
            error.to_string().contains("Bluetooth service changed"),
            "{error}"
        );
        assert!(client.inventory().await.is_err());
        let next = Bluez::on(bus.connection()).await.unwrap();
        assert_eq!(
            next.inventory().await.unwrap().keyboards[0].link,
            Link::Connected
        );
    });
}

#[test]
fn a_canceled_scan_never_starts_discovery() {
    run(async |bus| {
        let service = bus.bluez();
        inventory(&service, || devices(false, false));
        let calls = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = calls.clone();
        support::serve(
            &service,
            support::ADAPTER,
            "org.bluez.Adapter1",
            "<method name='StartDiscovery'/><method name='StopDiscovery'/>",
            move |method, _, reply| {
                log.borrow_mut().push(method.to_string());
                reply.return_value(None);
            },
        );
        let client = Bluez::on(bus.connection()).await.unwrap();
        let mut shown = false;
        client
            .scan(std::future::ready(()), |_| {
                shown = true;
                Ok(false)
            })
            .await
            .unwrap();
        assert!(
            calls.borrow().is_empty(),
            "canceled scan touched the adapter"
        );
        assert!(!shown);
    });
}

#[test]
fn failed_connections_cannot_become_success_after_an_unrelated_state_change() {
    use std::{cell::Cell, rc::Rc};
    for (kind, hint) in [
        ("org.bluez.Error.Failed", "Wake"),
        ("org.bluez.Error.NotReady", "Bluetooth settings"),
        ("org.bluez.Error.InProgress", "in progress"),
        ("org.freedesktop.DBus.Error.NoReply", "Connect"),
        ("org.freedesktop.DBus.Error.AccessDenied", "Connect"),
        ("org.bluez.Error.NotSupported", "Connect"),
    ] {
        run(async |bus| {
            let service = bus.bluez();
            let connected = Rc::new(Cell::new(false));
            let state = connected.clone();
            inventory(&service, move || devices(true, state.get()));
            support::serve(
                &service,
                support::DEVICE,
                "org.bluez.Device1",
                "<method name='Connect'/>",
                move |_, _, reply| {
                    connected.set(true);
                    reply.return_dbus_error(kind, "123456");
                },
            );
            let client = Bluez::on(bus.connection()).await.unwrap();
            let saved = client.inventory().await.unwrap().keyboards.remove(0);
            let message = client.connect(&saved).await.unwrap_err().to_string();
            assert!(message.contains(hint), "Connect failure {kind}: {message}");
            assert!(!message.contains("123456"));
        });
    }
}

#[test]
fn empty_status_suggests_a_scan_on_standard_error() {
    run(async |bus| {
        let service = bus.bluez();
        inventory(&service, support::empty_inventory);
        let mut command = bus.command();
        let result = gio::spawn_blocking(move || command.arg("status").output().unwrap())
            .await
            .unwrap();
        assert!(result.status.success());
        assert!(result.stdout.is_empty());
        assert!(String::from_utf8_lossy(&result.stderr).contains("keyboard-pair scan"));
    });
}

#[test]
fn connection_race_requires_readback_before_success() {
    use std::{cell::Cell, rc::Rc};
    for already_connected in [true, false] {
        run(async |bus| {
            let service = bus.bluez();
            let state = Rc::new(Cell::new(false));
            let live = state.clone();
            inventory(&service, move || devices(true, live.get()));
            support::serve(
                &service,
                support::DEVICE,
                "org.bluez.Device1",
                "<method name='Connect'/>",
                move |_, _, request| {
                    state.set(already_connected);
                    request.return_dbus_error(
                        "org.bluez.Error.AlreadyConnected",
                        "Check the actual link",
                    );
                },
            );
            let client = Bluez::on(bus.connection()).await.unwrap();
            let saved = client.inventory().await.unwrap().keyboards.remove(0);
            let result = client.connect(&saved).await;
            if already_connected {
                assert_eq!(result.unwrap().link, Link::Connected);
            } else {
                assert!(matches!(
                    result,
                    Err(keyboard_pair::bluez::Error::Disconnected)
                ));
            }
        });
    }
}

#[test]
fn stop_waiting_for_connect_without_disconnect_or_new_pairing() {
    use futures::{channel::oneshot, join, select_biased};
    use std::{cell::RefCell, time::Duration};
    run(async |bus| {
        let service = bus.bluez();
        inventory(&service, || devices(true, false));
        let (start, mut started) = oneshot::channel();
        let start = RefCell::new(Some(start));
        support::serve(
            &service,
            support::DEVICE,
            "org.bluez.Device1",
            "<method name='Connect'/>",
            move |_, _, request| {
                start.borrow_mut().take().unwrap().send(request).unwrap();
            },
        );
        let client = Bluez::on(bus.connection()).await.unwrap();
        let keyboard = client.inventory().await.unwrap().keyboards.remove(0);
        let (abort, aborted) = oneshot::channel();
        let (done, mut stopping) = oneshot::channel();
        let input = async {
            let pending = select_biased! {
                request = started => request.unwrap(),
                _ = stopping => panic!("The client returned before calling Connect"),
            };
            abort.send(()).unwrap();
            let canceled = gio::glib::future_with_timeout(Duration::from_secs(1), stopping).await;
            pending.return_value(None);
            assert!(
                canceled.is_ok(),
                "cancellation must finish before Connect replies"
            );
        };
        let attempt = async {
            let result = client
                .pair(&keyboard, |_| {}, async { aborted.await.unwrap() })
                .await;
            let _ = done.send(());
            result
        };
        let (result, ()) = join!(attempt, input);
        assert!(matches!(
            result,
            Err(keyboard_pair::bluez::Error::Cancelled)
        ));
    });
}

#[test]
fn terminal_waits_for_the_selected_slot_and_stops_its_scan() {
    use gio::glib::{prelude::*, variant::ObjectPath};
    use std::collections::BTreeMap;
    use std::{cell::Cell, rc::Rc};
    run(async |bus| {
        let service = bus.bluez();
        let scanning = Rc::new(Cell::new(false));
        let state = scanning.clone();
        let announced = Cell::new(false);
        let sender = service.downgrade();
        inventory(&service, move || {
            if announced.get() {
                return devices(true, true);
            }
            if state.get() {
                let path = ObjectPath::try_from(support::DEVICE).unwrap();
                let props = support::keyboard_properties("REALFORCE_1", true, true);
                let added = (path, BTreeMap::from([("org.bluez.Device1", props)])).to_variant();
                sender
                    .upgrade()
                    .unwrap()
                    .emit_signal(
                        None,
                        "/",
                        "org.freedesktop.DBus.ObjectManager",
                        "InterfacesAdded",
                        Some(&added),
                    )
                    .unwrap();
                announced.set(true);
            }
            support::empty_inventory()
        });
        let stopped = Rc::new(Cell::new(false));
        let stopped_on_bus = stopped.clone();
        support::serve(
            &service,
            support::ADAPTER,
            "org.bluez.Adapter1",
            "<method name='StartDiscovery'/><method name='StopDiscovery'/>",
            move |method, _, reply| {
                if method == "StartDiscovery" {
                    scanning.set(true);
                } else {
                    stopped_on_bus.set(true);
                }
                reply.return_value(None);
            },
        );
        let mut command = bus.terminal("REALFORCE_1");
        let output = gio::spawn_blocking(move || command.output().unwrap())
            .await
            .unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(output.status.success(), "{text}");
        assert!(text.contains("Fn+P") && text.contains("Fn+1"), "{text}");
        assert!(text.contains("REALFORCE_1    hci0/4455    Connected"));
        assert!(stopped.get());
    });
}

#[test]
fn interrupt_stops_only_the_active_scan() {
    for signal in ["-INT", "-TERM", "-HUP"] {
        for args in [&["scan"][..], &["scan", "3"]] {
            check_scan_interrupt(args, signal);
        }
    }
}

fn check_scan_interrupt(args: &[&str], interrupt: &str) {
    use futures::{FutureExt, pin_mut, select_biased};
    use std::cell::RefCell;
    use std::process::{Command, Stdio};
    use std::rc::Rc;
    run(async |bus| {
        let service = bus.bluez();
        let history = Rc::new(RefCell::new(Vec::new()));
        let calls = history.clone();
        let pid = Rc::new(std::cell::Cell::new(None::<u32>));
        let repeat = pid.clone();
        let (start, started) = futures::channel::oneshot::channel();
        let start = RefCell::new(Some(start));
        support::serve(
            &service,
            support::ADAPTER,
            "org.bluez.Adapter1",
            "<method name='StartDiscovery'/><method name='StopDiscovery'/>",
            move |method, _, reply| {
                calls.borrow_mut().push(method.to_owned());
                if method == "StopDiscovery" {
                    let target = repeat.get().unwrap().to_string();
                    assert!(
                        Command::new("kill")
                            .args(["-INT", &target])
                            .status()
                            .unwrap()
                            .success()
                    );
                }
                reply.return_value(None);
                if let Some(sender) = start.borrow_mut().take() {
                    sender.send(()).unwrap();
                }
            },
        );
        inventory(&service, || devices(false, false));
        let child = bus
            .command()
            .args(args)
            .stderr(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        pid.set(Some(child.id()));
        let pid = child.id().to_string();
        let exit = gio::spawn_blocking(move || child.wait_with_output().unwrap()).fuse();
        pin_mut!(exit);
        select_biased! {
            request = started.fuse() => request.unwrap(),
            status = exit => panic!("Scan exited before discovery with {}", status.unwrap().status),
        }
        let signal = Command::new("kill")
            .args([interrupt, &pid])
            .status()
            .unwrap();
        assert!(signal.success());
        let output = exit.await.unwrap();
        assert_eq!(
            *history.borrow(),
            ["StartDiscovery", "StopDiscovery"],
            "missing cleanup for {interrupt}"
        );
        assert_eq!(
            output.status.code(),
            Some(130),
            "cleanup interrupted for {interrupt}"
        );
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
            let mut command = bus.command();
            let output = gio::spawn_blocking(move || command.arg("status").output().unwrap())
                .await
                .unwrap();
            assert!(!output.status.success());
            assert!(String::from_utf8(output.stderr).unwrap().contains(text));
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
        let changed = |bus: &gio::DBusConnection, connected: bool| {
            let data = BTreeMap::from([("Connected", connected.to_variant())]);
            let args = ("org.bluez.Device1", data, Vec::<String>::new()).to_variant();
            bus.emit_signal(
                None,
                support::DEVICE,
                "org.freedesktop.DBus.Properties",
                "PropertiesChanged",
                Some(&args),
            )
            .unwrap();
        };
        let duplicate = std::rc::Rc::new(std::cell::Cell::new(false));
        let pending = duplicate.clone();
        let connected = std::cell::Cell::new(false);
        let sender = service.downgrade();
        inventory(&service, move || {
            let snapshot = devices(true, connected.get());
            if pending.replace(false) {
                connected.set(true);
                changed(&sender.upgrade().unwrap(), true);
            }
            snapshot
        });
        let client = Bluez::on(bus.connection()).await.unwrap();
        let mut links = Vec::new();
        let deadline = gio::glib::timeout_future(std::time::Duration::from_secs(2));
        client
            .scan(deadline, |view| {
                let link = view.keyboards[0].link;
                links.push(link);
                if links.len() == 1 {
                    duplicate.set(true);
                    changed(&service, false);
                }
                Ok(link == Link::Connected)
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
            .scan(
                gio::glib::timeout_future(std::time::Duration::from_secs(2)),
                |state| {
                    names.push(state.keyboards[0].name.clone());
                    Ok(true)
                },
            )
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
