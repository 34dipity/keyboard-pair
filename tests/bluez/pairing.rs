use crate::support::{self, Bus, DEVICE, devices_named, inventory, run};
use futures::{FutureExt, StreamExt, channel::mpsc, pin_mut, select_biased};
use gio::glib::{self, Variant, prelude::*, variant::ObjectPath};
use gio::{DBusCallFlags, DBusConnection, DBusMethodInvocation};
use keyboard_pair::{bluez::Bluez, devices::Link, passkey::Passkey};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

#[test]
fn terminal_interrupt_erases_the_code_and_stops_pairing() {
    for repeat in [false, true] {
        use std::io::Write;
        use std::process::Stdio;
        run(async |bus| {
            let mut radio = Radio::start(bus);
            let mut child = bus
                .terminal("REALFORCE_1")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let mut keys = child.stdin.take().unwrap();
            let app = gio::spawn_blocking(move || child.wait_with_output().unwrap());
            let exchange = async {
                let (agent, pair) = radio.begin().await;
                agent
                    .call(&radio.service, "DisplayPasskey", report(DEVICE, 42, 3))
                    .await
                    .unwrap();
                keys.write_all(b"\x03").unwrap();
                let stop = radio.receive("CancelPairing").await;
                if repeat {
                    keys.write_all(b"\x03").unwrap();
                    agent
                        .call(&radio.service, "Cancel", ().to_variant())
                        .await
                        .expect("second interrupt cut short cleanup");
                }
                pair.return_dbus_error("org.bluez.Error.AuthenticationCanceled", "Canceled");
                stop.return_value(None);
                radio.end(&agent).await;
            };
            let (result, ()) = run_pairing(app, exchange).await;
            let output = result.unwrap();
            let text = String::from_utf8(output.stdout).unwrap();
            assert_eq!(output.status.code(), Some(130), "{text:?}");
            let (_, after) = text.split_once("000042    3/6").unwrap();
            let (_, after) = after.split_once("\r\x1b[2K").expect("code was not erased");
            assert!(after.contains("Pairing canceled."), "{after:?}");
            assert!(!after.contains("000042"));
            assert!(radio.calls.try_recv().is_err());
        });
    }
}

#[test]
fn a_missing_keyboard_needs_a_terminal_before_scanning() {
    run(async |bus| {
        let service = bus.bluez();
        inventory(&service, support::empty_inventory);
        let mut command = bus.command();
        let output =
            gio::spawn_blocking(move || command.args(["pair", "Travel Keys"]).output().unwrap())
                .await
                .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        let message = String::from_utf8(output.stderr).unwrap();
        assert!(
            message.contains("terminal") && message.contains("gui"),
            "{message}"
        );
        assert!(!message.contains("Scanning"));
    });
}

#[test]
fn a_missing_keyboard_gets_the_generic_pairing_hint_without_slot_keys() {
    run(async |bus| {
        let service = bus.bluez();
        support::adapter(&service);
        let first = Cell::new(true);
        inventory(&service, move || {
            if first.replace(false) {
                support::empty_inventory()
            } else {
                devices_named("Travel Keys", true, true)
            }
        });
        let mut command = bus.terminal("Travel Keys");
        let output = gio::spawn_blocking(move || command.output().unwrap())
            .await
            .unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(output.status.success(), "{text}");
        assert!(text.contains("Put the keyboard in pairing mode."), "{text}");
        assert!(!text.contains("Fn+") && !text.contains("PIN"));
        assert!(text.contains("Travel Keys    hci0/4455    Connected"));
    });
}

#[test]
fn saved_choice_requires_a_current_bond_on_an_active_adapter() {
    use keyboard_pair::bluez::Error;
    use std::collections::BTreeMap;
    run(async |bus| {
        let service = bus.bluez();
        let status = Rc::new(Cell::new(Link::Saved));
        let live = status.clone();
        let keyboard = Rc::new(Cell::new(true));
        let classified = keyboard.clone();
        inventory(&service, move || {
            let adapter = |powered: bool| {
                BTreeMap::from([(
                    "org.bluez.Adapter1",
                    BTreeMap::from([("Powered", powered.to_variant())]),
                )])
            };
            let state = live.get();
            let mut props = support::keyboard_properties("Desk", state != Link::Available, false);
            props.insert("Blocked", (state == Link::Blocked).to_variant());
            if !classified.get() {
                props.insert("Appearance", 0x03c2_u16.to_variant());
            }
            let objects = BTreeMap::from([
                (
                    ObjectPath::try_from(support::ADAPTER).unwrap(),
                    adapter(state != Link::Disabled),
                ),
                (
                    ObjectPath::try_from("/org/bluez/hci1").unwrap(),
                    adapter(true),
                ),
                (
                    ObjectPath::try_from(DEVICE).unwrap(),
                    BTreeMap::from([("org.bluez.Device1", props)]),
                ),
            ]);
            (objects,).to_variant()
        });
        let client = Bluez::on(bus.connection()).await.unwrap();
        let saved = client.inventory().await.unwrap().keyboards.remove(0);
        assert_eq!(saved.link, Link::Saved);
        for next in [Link::Blocked, Link::Disabled, Link::Available] {
            status.set(next);
            let result = client
                .pair(
                    &saved,
                    |_| panic!("Unexpected code"),
                    std::future::pending(),
                )
                .await;
            assert!(
                matches!(
                    (next, &result),
                    (Link::Blocked, Err(Error::Blocked))
                        | (Link::Disabled, Err(Error::PoweredOff))
                        | (Link::Available, Err(Error::NotSaved))
                ),
                "{next:?}: {result:?}"
            );
        }
        status.set(Link::Saved);
        keyboard.set(false);
        assert!(matches!(client.connect(&saved).await, Err(Error::Missing)));
    });
}

#[test]
fn registration_loss_prevents_pair_and_removes_the_local_agent() {
    for released in [false, true] {
        run(async |bus| {
            let mut radio = Radio::start(bus);
            let client = Bluez::on(bus.connection()).await.unwrap();
            let keyboard = client.inventory().await.unwrap().keyboards.remove(0);
            let exchange = async {
                let registration = radio.receive("RegisterAgent").await;
                let (path, mode) = registration
                    .parameters()
                    .get::<(ObjectPath, String)>()
                    .unwrap();
                assert_eq!(mode, "DisplayOnly");
                let agent = Agent {
                    path,
                    client: registration.sender().unwrap().to_string(),
                };
                let early = agent
                    .call(&radio.service, "DisplayPasskey", report(DEVICE, 42, 0))
                    .await;
                assert!(early.unwrap_err().to_string().contains("Rejected"));
                if released {
                    agent
                        .call(&radio.service, "Release", ().to_variant())
                        .await
                        .unwrap();
                    registration.return_value(None);
                } else {
                    registration.return_dbus_error("org.bluez.Error.AlreadyExists", "123456");
                }
                agent
            };
            let attempt = client.pair(
                &keyboard,
                |code| assert!(code.is_none()),
                std::future::pending(),
            );
            let (outcome, agent) =
                glib::future_with_timeout(Duration::from_secs(2), run_pairing(attempt, exchange))
                    .await
                    .unwrap();
            let error = outcome.unwrap_err();
            if released {
                assert!(matches!(error, keyboard_pair::bluez::Error::Agent));
            } else {
                assert!(matches!(
                    error,
                    keyboard_pair::bluez::Error::Call("RegisterAgent", _)
                ));
            }
            assert!(!error.to_string().contains("123456"));
            assert!(radio.calls.try_recv().is_err());
            assert!(
                agent
                    .call(&radio.service, "Cancel", ().to_variant())
                    .await
                    .is_err()
            );
        });
    }
}

#[test]
fn a_completed_request_and_a_removed_agent_need_no_extra_cleanup() {
    use keyboard_pair::bluez::Error;
    for response in ["DoesNotExist", "Failed"] {
        run(async |bus| {
            let mut radio = Radio::start(bus);
            let client = Bluez::on(bus.connection()).await.unwrap();
            let keyboard = client.inventory().await.unwrap().keyboards.remove(0);
            let (cancel, cancelled) = futures::channel::oneshot::channel();
            let exchange = async {
                let (agent, pair) = radio.begin().await;
                cancel.send(()).unwrap();
                let stop = radio.receive("CancelPairing").await;
                pair.return_dbus_error("org.bluez.Error.AuthenticationCanceled", "Ended");
                stop.return_dbus_error(&format!("org.bluez.Error.{response}"), "123456");
                let unregister = radio.receive("UnregisterAgent").await;
                assert_eq!(
                    unregister.parameters().get::<(ObjectPath,)>().unwrap().0,
                    agent.path
                );
                unregister.return_dbus_error(&format!("org.bluez.Error.{response}"), "123456");
                agent
            };
            let (result, agent) = run_pairing(
                client.pair(&keyboard, |_| {}, async { cancelled.await.unwrap() }),
                exchange,
            )
            .await;
            let error = result.unwrap_err();
            assert!(!error.to_string().contains("123456"));
            if response == "DoesNotExist" {
                assert!(matches!(error, Error::Cancelled), "already gone: {error}");
            } else {
                let Error::Cleanup(first, unregister) = error else {
                    panic!("Lost cleanup failure")
                };
                assert!(matches!(*unregister, Error::Call("UnregisterAgent", _)));
                let Error::Cleanup(canceled, stop) = *first else {
                    panic!("Lost the pairing result")
                };
                assert!(matches!(*canceled, Error::Cancelled));
                assert!(matches!(*stop, Error::Call("CancelPairing", _)));
            }
            assert!(
                agent
                    .call(&radio.service, "Cancel", ().to_variant())
                    .await
                    .is_err()
            );
            assert!(radio.calls.try_recv().is_err());
        });
    }
}

#[test]
fn agent_advertises_only_display_and_lifecycle_methods_on_the_bus() {
    run(async |bus| {
        let mut radio = Radio::start(bus);
        let client = Bluez::on(bus.connection()).await.unwrap();
        let keyboard = client.inventory().await.unwrap().keyboards.remove(0);
        let exchange = async {
            let (agent, pair) = radio.begin().await;
            let xml = radio
                .service
                .call_future(
                    Some(&agent.client),
                    &agent.path,
                    "org.freedesktop.DBus.Introspectable",
                    "Introspect",
                    None,
                    None,
                    DBusCallFlags::NONE,
                    2000,
                )
                .await
                .unwrap()
                .get::<(String,)>()
                .unwrap()
                .0;
            let interface = gio::DBusNodeInfo::for_xml(&xml)
                .unwrap()
                .lookup_interface("org.bluez.Agent1")
                .unwrap();
            for method in ["DisplayPasskey", "DisplayPinCode", "Cancel", "Release"] {
                assert!(
                    interface.lookup_method(method).is_some(),
                    "missing {method}"
                );
            }
            for method in [
                "RequestPinCode",
                "RequestPasskey",
                "RequestConfirmation",
                "RequestAuthorization",
                "AuthorizeService",
            ] {
                assert!(
                    interface.lookup_method(method).is_none(),
                    "unexpected {method}"
                );
            }
            let device = ObjectPath::try_from(DEVICE).unwrap();
            for (method, args) in [
                ("DisplayPasskey", (DEVICE, 42_u32, 2_u16).to_variant()),
                ("DisplayPasskey", (&device, 42_u16, 2_u16).to_variant()),
                ("DisplayPasskey", (&device, 42_u32, 2_u32).to_variant()),
                ("DisplayPinCode", (&device, 42_u32).to_variant()),
                ("DisplayPinCode", (DEVICE, "000042").to_variant()),
                ("Cancel", (&device,).to_variant()),
                ("Release", (true,).to_variant()),
            ] {
                let err = agent.call(&radio.service, method, args).await.unwrap_err();
                assert!(err.matches(gio::DBusError::InvalidArgs), "{method}: {err}");
            }
            let reply = agent
                .call(&radio.service, "DisplayPasskey", report(DEVICE, 42, 0))
                .await
                .unwrap();
            assert_eq!(reply.get::<()>(), Some(()));
            radio.paired.set(true);
            pair.return_value(None);
            radio.end(&agent).await;
        };
        let (outcome, ()) = run_pairing(
            client.pair(&keyboard, |_| {}, std::future::pending()),
            exchange,
        )
        .await;
        assert_eq!(outcome.unwrap().link, Link::Connected);
    });
}

#[test]
fn replacement_clears_the_code_without_retrying_on_the_new_service() {
    run(async |bus| {
        let mut radio = Radio::start(bus);
        let client = Bluez::on(bus.connection()).await.unwrap();
        let keyboard = client.inventory().await.unwrap().keyboards.remove(0);
        let visible = Rc::new(Cell::new(false));
        let screen = visible.clone();
        let attempt = client.pair(
            &keyboard,
            move |code| screen.set(code.is_some()),
            std::future::pending(),
        );
        let new_calls = Rc::new(Cell::new(0));
        let attempts = new_calls.clone();
        let exchange = async {
            let (agent, pair) = radio.begin().await;
            agent
                .call(&radio.service, "DisplayPasskey", report(DEVICE, 42, 2))
                .await
                .unwrap();
            assert!(visible.get());
            let replacement = bus.replace_bluez(&radio.service);
            inventory(&replacement, || support::devices(false, false));
            support::serve(
                &replacement,
                DEVICE,
                "org.bluez.Device1",
                "<method name='Pair'/>",
                move |_, _, reply| {
                    attempts.set(attempts.get() + 1);
                    reply.return_value(None);
                },
            );
            (agent, pair, replacement)
        };
        let (outcome, (agent, pair, _replacement)) =
            glib::future_with_timeout(Duration::from_secs(2), run_pairing(attempt, exchange))
                .await
                .expect("pairing waited for the old service");
        assert_eq!(
            outcome.unwrap_err().to_string(),
            "The Bluetooth service changed or stopped. Scan again to select the keyboard."
        );
        assert!(!visible.get());
        assert!(
            agent
                .call(&radio.service, "DisplayPasskey", report(DEVICE, 42, 3))
                .await
                .is_err()
        );
        pair.return_value(None);
        assert_eq!(new_calls.get(), 0);
        assert!(radio.calls.try_recv().is_err());
    });
}

async fn run_pairing<T, U>(
    client: impl Future<Output = T>,
    exchange: impl Future<Output = U>,
) -> (T, U) {
    let client = client.fuse();
    pin_mut!(client);
    select_biased! {
        done = exchange.fuse() => (client.await, done),
        _ = client => panic!("Client returned before completing the expected D-Bus exchange"),
    }
}

#[test]
fn terminal_pairs_another_keyboard_by_name_without_slot_or_pin_progress_hints() {
    run(async |bus| {
        let mut radio = Radio::named(bus, "Office Keyboard");
        let mut command = bus.terminal("Office Keyboard");
        let app = gio::spawn_blocking(move || command.output().unwrap());
        let exchange = async {
            let (agent, pair) = radio.begin().await;
            let args = (ObjectPath::try_from(DEVICE).unwrap(), "023400").to_variant();
            agent
                .call(&radio.service, "DisplayPinCode", args)
                .await
                .unwrap();
            radio.paired.set(true);
            pair.return_value(None);
            radio.end(&agent).await;
        };
        let (result, ()) = run_pairing(app, exchange).await;
        let result = result.unwrap();
        let text = String::from_utf8(result.stdout).unwrap();
        assert!(result.status.success() && text.contains("023400"));
        assert!(text.contains("Office Keyboard    hci0/4455    Connected"));
        assert!(!text.contains("Fn+P"));
        assert!(!text.contains("0/6"), "no progress report");
    });
}

#[test]
fn timeout_stops_the_pairing_attempt_before_unregistering() {
    run(async |bus| {
        let mut radio = Radio::start(bus);
        let client = Bluez::on(bus.connection()).await.unwrap();
        let keyboard = client.inventory().await.unwrap().keyboards.remove(0);
        for kind in ["NoReply", "Timeout", "TimedOut"] {
            let exchange = async {
                let (agent, pair) = radio.begin().await;
                pair.return_dbus_error(&format!("org.freedesktop.DBus.Error.{kind}"), "No reply");
                radio.receive("CancelPairing").await.return_value(None);
                radio.end(&agent).await;
            };
            let (result, ()) = run_pairing(
                client.pair(&keyboard, |_| {}, std::future::pending()),
                exchange,
            )
            .await;
            assert!(
                matches!(result, Err(keyboard_pair::bluez::Error::PairTimeout(_))),
                "{kind}: {result:?}"
            );
        }
    });
}

#[test]
fn explain_pairing_failures_without_echoing_remote_details() {
    run(async |bus| {
        let mut radio = Radio::start(bus);
        let client = Bluez::on(bus.connection()).await.unwrap();
        let keyboard = client.inventory().await.unwrap().keyboards.remove(0);
        for (failure, expected) in [
            ("AlreadyExists", "already paired"),
            ("InvalidArguments", "Bluetooth settings"),
            ("Failed", "pairing mode"),
            ("AuthenticationFailed", "six digits"),
            ("AuthenticationRejected", "pairing mode"),
            ("AuthenticationTimeout", "timed out"),
            ("AuthenticationCanceled", "canceled"),
            ("ConnectionAttemptFailed", "Wake"),
        ] {
            let exchange = async {
                let (agent, pair) = radio.begin().await;
                pair.return_dbus_error(&format!("org.bluez.Error.{failure}"), "123456");
                radio.end(&agent).await;
            };
            let (result, ()) = run_pairing(
                client.pair(&keyboard, |_| {}, std::future::pending()),
                exchange,
            )
            .await;
            let reason = result.unwrap_err().to_string();
            assert!(reason.contains(expected), "{reason}");
            assert!(!reason.contains("123456"));
        }
    });
}

#[test]
fn terminal_uses_one_line_for_the_code_and_erases_it_before_the_result() {
    run(async |bus| {
        let mut radio = Radio::start(bus);
        let mut command = bus.terminal("realforce_1");
        let app = gio::spawn_blocking(move || command.output().unwrap());
        let exchange = async {
            let (agent, pair) = radio.begin().await;
            for count in [0, 2, 6] {
                agent
                    .call(&radio.service, "DisplayPasskey", report(DEVICE, 42, count))
                    .await
                    .unwrap();
            }
            radio.paired.set(true);
            pair.return_value(None);
            radio.end(&agent).await;
        };
        let (result, ()) = run_pairing(app, exchange).await;
        let result = result.unwrap();
        let text = String::from_utf8(result.stdout).unwrap();
        assert!(result.status.success(), "{text}");
        let entry = text.lines().find(|line| line.contains("000042")).unwrap();
        assert_eq!(text.lines().filter(|l| l.contains("000042")).count(), 1);
        for count in [0, 2, 6] {
            assert!(entry.contains(&format!("000042    {count}/6")));
        }
        assert!(entry.contains("\r\u{1b}[2KREALFORCE_1    hci0/4455    Connected"));
        assert!(text.contains("Enter"));
        assert!(!text.contains("org.bluez"));
    });
}

#[test]
fn redirected_prompts_cannot_write_a_passkey_into_a_file() {
    run(async |bus| {
        let mut radio = Radio::start(bus);
        let mut command = bus.command();
        let result =
            gio::spawn_blocking(move || command.args(["pair", "REALFORCE_1"]).output().unwrap())
                .await
                .unwrap();
        let error = String::from_utf8(result.stderr).unwrap();
        assert!(
            error.contains("terminal") && error.contains("gui"),
            "{error}"
        );
        assert_eq!(result.status.code(), Some(1));
        assert!(result.stdout.is_empty());
        assert!(radio.calls.try_recv().is_err());
    });
}

#[test]
fn saved_keyboard_by_short_id_needs_no_code_or_display() {
    run(async |bus| {
        let mut radio = Radio::start(bus);
        radio.paired.set(true);
        let mut command = bus.command();
        let result =
            gio::spawn_blocking(move || command.args(["pair", "hci0/4455"]).output().unwrap())
                .await
                .unwrap();
        assert!(result.status.success());
        assert_eq!(result.stdout, b"REALFORCE_1    hci0/4455    Connected\n");
        assert!(radio.calls.try_recv().is_err());
    });
}

#[test]
fn cancellation_during_registration_only_unregisters_the_agent() {
    run(async |bus| {
        let mut radio = Radio::start(bus);
        let client = Bluez::on(bus.connection()).await.unwrap();
        let keyboard = client.inventory().await.unwrap().keyboards.remove(0);
        let (cancel, cancelled) = futures::channel::oneshot::channel();
        let exchange = async {
            let register = radio.receive("RegisterAgent").await;
            cancel.send(()).unwrap();
            register.return_value(None);
            let first = glib::future_with_timeout(Duration::from_secs(3), radio.calls.next())
                .await
                .unwrap()
                .unwrap();
            let started = first.method_name() == "Pair";
            let unregister = if started {
                let stop = radio.receive("CancelPairing").await;
                first.return_dbus_error("org.bluez.Error.AuthenticationCanceled", "Canceled");
                stop.return_value(None);
                radio.receive("UnregisterAgent").await
            } else {
                first
            };
            assert_eq!(unregister.method_name(), "UnregisterAgent");
            unregister.return_value(None);
            started
        };
        let (result, started) = run_pairing(
            client.pair(&keyboard, |_| {}, async { cancelled.await.unwrap() }),
            exchange,
        )
        .await;
        assert!(!started);
        assert!(matches!(
            result,
            Err(keyboard_pair::bluez::Error::Cancelled)
        ));
    });
}

#[test]
fn already_canceled_operations_never_touch_the_agent_or_device() {
    run(async |bus| {
        let mut radio = Radio::start(bus);
        let client = Bluez::on(bus.connection()).await.unwrap();
        let keyboard = client.inventory().await.unwrap().keyboards.remove(0);
        let outcome = glib::future_with_timeout(
            Duration::from_secs(1),
            client.pair(&keyboard, |_| {}, std::future::ready(())),
        )
        .await;
        assert!(matches!(
            outcome,
            Ok(Err(keyboard_pair::bluez::Error::Cancelled))
        ));
        assert!(radio.calls.try_recv().is_err());
    });
}

#[test]
fn release_hides_the_code_and_skips_duplicate_unregistration() {
    run(async |bus| {
        let mut radio = Radio::start(bus);
        let client = Bluez::on(bus.connection()).await.unwrap();
        let keyboard = client.inventory().await.unwrap().keyboards.remove(0);
        let visible = Rc::new(Cell::new(false));
        let screen = visible.clone();
        let exchange = async {
            let (agent, pair) = radio.begin().await;
            agent
                .call(&radio.service, "DisplayPasskey", report(DEVICE, 23, 1))
                .await
                .unwrap();
            agent
                .call(&radio.service, "Release", ().to_variant())
                .await
                .unwrap();
            assert!(!visible.get());
            agent
                .call(&radio.service, "Cancel", ().to_variant())
                .await
                .unwrap();
            assert!(
                agent
                    .call(&radio.service, "DisplayPasskey", report(DEVICE, 23, 2))
                    .await
                    .is_err()
            );
            pair.return_dbus_error("org.bluez.Error.AuthenticationCanceled", "Canceled");
        };
        let (result, ()) = run_pairing(
            client.pair(
                &keyboard,
                move |key| screen.set(key.is_some()),
                std::future::pending(),
            ),
            exchange,
        )
        .await;
        assert!(result.is_err());
        assert!(radio.calls.try_recv().is_err());
    });
}

#[test]
fn dismiss_only_on_a_bluez_request_and_keep_waiting_for_the_outcome() {
    run(async |bus| {
        let mut radio = Radio::start(bus);
        let client = Bluez::on(bus.connection()).await.unwrap();
        let keyboard = client.inventory().await.unwrap().keyboards.remove(0);
        let visible = Rc::new(Cell::new(false));
        let screen = visible.clone();
        let exchange = async {
            let (agent, pair) = radio.begin().await;
            agent
                .call(&radio.service, "DisplayPasskey", report(DEVICE, 23, 6))
                .await
                .unwrap();
            assert!(
                agent
                    .call(&bus.connection(), "Cancel", ().to_variant())
                    .await
                    .is_err()
            );
            assert!(visible.get());
            agent
                .call(&radio.service, "Cancel", ().to_variant())
                .await
                .unwrap();
            assert!(!visible.get());
            let late = agent
                .call(&radio.service, "DisplayPasskey", report(DEVICE, 23, 6))
                .await;
            assert!(late.is_err());
            assert!(!visible.get());
            radio.paired.set(true);
            pair.return_value(None);
            radio.end(&agent).await;
        };
        let (result, ()) = run_pairing(
            client.pair(
                &keyboard,
                move |key| screen.set(key.is_some()),
                std::future::pending(),
            ),
            exchange,
        )
        .await;
        assert_eq!(result.unwrap().link, Link::Connected);
    });
}

#[test]
fn legacy_display_requires_a_valid_code_for_the_selected_keyboard() {
    run(async |bus| {
        let mut radio = Radio::start(bus);
        let client = Bluez::on(bus.connection()).await.unwrap();
        let keyboard = client.inventory().await.unwrap().keyboards.remove(0);
        let visible = Rc::new(RefCell::new(None));
        let screen = visible.clone();
        let exchange = async {
            let (agent, pair) = radio.begin().await;
            let message = |code: &str| (ObjectPath::try_from(DEVICE).unwrap(), code).to_variant();
            assert!(
                agent
                    .call(&radio.service, "DisplayPinCode", message("12"))
                    .await
                    .is_err()
            );
            agent
                .call(&radio.service, "DisplayPinCode", message("000098"))
                .await
                .unwrap();
            assert_eq!(visible.borrow().as_deref(), Some("000098"));
            for (method, args) in [
                ("DisplayPinCode", message("000098")),
                ("DisplayPinCode", message("123456")),
                ("DisplayPasskey", report(DEVICE, 98, 1)),
            ] {
                let update = agent.call(&radio.service, method, args).await;
                assert!(update.is_err(), "replaced the legacy PIN");
                assert_eq!(visible.borrow().as_deref(), Some("000098"));
            }
            radio.paired.set(true);
            pair.return_value(None);
            radio.end(&agent).await;
        };
        let (result, ()) = run_pairing(
            client.pair(
                &keyboard,
                move |key| *screen.borrow_mut() = key.map(|v| v.digits().to_owned()),
                std::future::pending(),
            ),
            exchange,
        )
        .await;
        assert_eq!(result.unwrap().link, Link::Connected);
        assert!(visible.borrow().is_none());
    });
}

#[test]
fn saved_after_selection_never_calls_pair_again() {
    run(async |bus| {
        let mut radio = Radio::start(bus);
        let client = Bluez::on(bus.connection()).await.unwrap();
        let keyboard = client.inventory().await.unwrap().keyboards.remove(0);
        radio.paired.set(true);
        let device = client
            .pair(
                &keyboard,
                |_| panic!("No code expected"),
                std::future::pending(),
            )
            .await
            .unwrap();
        assert_eq!(device.link, Link::Connected);
        assert!(radio.calls.try_recv().is_err());
    });
}

#[test]
fn cancel_pending_request_hides_the_code_before_cleanup() {
    run(async |bus| {
        let mut radio = Radio::start(bus);
        let client = Bluez::on(bus.connection()).await.unwrap();
        let keyboard = client.inventory().await.unwrap().keyboards.remove(0);
        let (cancel, cancelled) = futures::channel::oneshot::channel();
        let visible = Rc::new(Cell::new(false));
        let screen = visible.clone();
        let exchange = async {
            let (agent, pair) = radio.begin().await;
            agent
                .call(&radio.service, "DisplayPasskey", report(DEVICE, 23, 0))
                .await
                .unwrap();
            assert!(visible.get());
            cancel.send(()).unwrap();
            let stop = radio.receive("CancelPairing").await;
            assert!(!visible.get());
            let late = agent
                .call(&radio.service, "DisplayPasskey", report(DEVICE, 23, 1))
                .await;
            assert!(late.is_err());
            assert!(!visible.get());
            assert_eq!(stop.sender(), pair.sender());
            pair.return_dbus_error("org.bluez.Error.AuthenticationCanceled", "Canceled");
            stop.return_value(None);
            radio.end(&agent).await;
        };
        let (result, ()) = run_pairing(
            client.pair(&keyboard, move |key| screen.set(key.is_some()), async {
                cancelled.await.unwrap()
            }),
            exchange,
        )
        .await;
        assert!(matches!(
            result,
            Err(keyboard_pair::bluez::Error::Cancelled)
        ));
    });
}

#[test]
fn accepts_only_the_selected_device_and_the_registered_service() {
    run(async |bus| {
        let mut radio = Radio::start(bus);
        let client = Bluez::on(bus.connection()).await.unwrap();
        let keyboard = client.inventory().await.unwrap().keyboards.remove(0);
        let visible = Rc::new(Cell::new(false));
        let screen = visible.clone();
        let exchange = async {
            let (agent, pair) = radio.begin().await;
            let other = bus.connection();
            for (sender, message) in [
                (&other, report(DEVICE, 10, 0)),
                (
                    &radio.service,
                    report("/org/bluez/hci0/dev_00_11_22_33_44_56", 10, 0),
                ),
                (&radio.service, report(DEVICE, 1_000_000, 0)),
                (&radio.service, report(DEVICE, 10, 7)),
            ] {
                assert!(agent.call(sender, "DisplayPasskey", message).await.is_err());
                assert!(!visible.get());
            }
            pair.return_dbus_error("org.bluez.Error.AuthenticationFailed", "Bad pairing");
            radio.end(&agent).await;
        };
        let (result, ()) = run_pairing(
            client.pair(
                &keyboard,
                move |key| screen.set(key.is_some()),
                std::future::pending(),
            ),
            exchange,
        )
        .await;
        assert!(result.is_err());
    });
}

pub(super) struct Radio {
    pub(super) service: DBusConnection,
    calls: mpsc::UnboundedReceiver<DBusMethodInvocation>,
    pub(super) paired: Rc<Cell<bool>>,
}

impl Radio {
    pub(super) fn start(bus: &Bus) -> Self {
        Self::named(bus, "REALFORCE_1")
    }

    fn named(bus: &Bus, name: &'static str) -> Self {
        let service = bus.bluez();
        let paired = Rc::new(Cell::new(false));
        let current = paired.clone();
        inventory(&service, move || {
            devices_named(name, current.get(), current.get())
        });
        let (tx, calls) = mpsc::unbounded();
        let agent = tx.clone();
        support::serve(
            &service,
            "/org/bluez",
            "org.bluez.AgentManager1",
            "<method name='RegisterAgent'><arg type='o'/><arg type='s'/></method>
             <method name='UnregisterAgent'><arg type='o'/></method>",
            move |_, _, request| agent.unbounded_send(request).unwrap(),
        );
        support::serve(
            &service,
            DEVICE,
            "org.bluez.Device1",
            "<method name='Pair'/><method name='CancelPairing'/>",
            move |_, _, request| tx.unbounded_send(request).unwrap(),
        );
        Self {
            service,
            calls,
            paired,
        }
    }

    pub(super) async fn receive(&mut self, expected: &str) -> DBusMethodInvocation {
        let request = glib::future_with_timeout(Duration::from_secs(3), self.calls.next())
            .await
            .unwrap_or_else(|_| panic!("Missing {expected}"))
            .unwrap();
        assert_eq!(request.method_name(), expected);
        request
    }

    pub(super) async fn begin(&mut self) -> (Agent, DBusMethodInvocation) {
        let register = self.receive("RegisterAgent").await;
        let (path, capability) = register.parameters().get::<(ObjectPath, String)>().unwrap();
        assert_eq!(capability, "DisplayOnly");
        let client = register.sender().unwrap().to_string();
        register.return_value(None);
        let pair = self.receive("Pair").await;
        assert_eq!(pair.sender().unwrap(), client);
        assert_eq!(pair.object_path(), DEVICE);
        (Agent { client, path }, pair)
    }

    pub(super) async fn end(&mut self, agent: &Agent) {
        let unregister = self.receive("UnregisterAgent").await;
        assert_eq!(
            unregister.parameters().get::<(ObjectPath,)>().unwrap().0,
            agent.path
        );
        unregister.return_value(None);
    }
}

pub(super) struct Agent {
    client: String,
    path: ObjectPath,
}

impl Agent {
    pub(super) async fn call(
        &self,
        service: &DBusConnection,
        method: &str,
        parameters: Variant,
    ) -> Result<Variant, glib::Error> {
        service
            .call_future(
                Some(&self.client),
                &self.path,
                "org.bluez.Agent1",
                method,
                Some(&parameters),
                None,
                DBusCallFlags::NONE,
                2000,
            )
            .await
    }
}

pub(super) fn report(device: &str, value: u32, entered: u16) -> Variant {
    (ObjectPath::try_from(device).unwrap(), value, entered).to_variant()
}

#[test]
fn delivers_the_full_passkey_updates_progress_and_clears_the_screen() {
    run(async |bus| {
        let mut radio = Radio::start(bus);
        let client = Bluez::on(bus.connection()).await.unwrap();
        let keyboard = client.inventory().await.unwrap().keyboards.remove(0);
        let screen = Rc::new(RefCell::new(Vec::new()));
        let events = screen.clone();
        let display = move |value: Option<Passkey>| {
            events
                .borrow_mut()
                .push(value.map(|key| (key.digits().to_owned(), key.entered())));
        };
        let exchange = async {
            let (agent, pair) = radio.begin().await;
            for n in [0, 1, 3, 2, 0, 6] {
                agent
                    .call(&radio.service, "DisplayPasskey", report(DEVICE, 42, n))
                    .await
                    .unwrap();
                assert_eq!(
                    screen.borrow().last(),
                    Some(&Some(("000042".to_owned(), Some(n))))
                );
            }
            for (method, args) in [
                ("DisplayPasskey", report(DEVICE, 43, 3)),
                (
                    "DisplayPinCode",
                    (ObjectPath::try_from(DEVICE).unwrap(), "000042").to_variant(),
                ),
            ] {
                let update = agent.call(&radio.service, method, args).await;
                assert!(update.is_err(), "replaced the passkey");
                assert_eq!(screen.borrow().len(), 6);
            }
            radio.paired.set(true);
            pair.return_value(None);
            radio.end(&agent).await;
        };
        let (result, ()) = run_pairing(
            client.pair(&keyboard, display, std::future::pending()),
            exchange,
        )
        .await;
        assert_eq!(result.unwrap().link, Link::Connected);
        assert_eq!(screen.borrow().last(), Some(&None));
    });
}
