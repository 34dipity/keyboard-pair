use crate::support::{self, Bus, devices, inventory};
use gio::glib;
use gtk::prelude::*;
use keyboard_pair::{bluez::Bluez, window};
use std::{cell::RefCell, rc::Rc, time::Duration};

#[gtk::test]
async fn failed_scan_waits_for_a_retry_before_showing_saved_devices() {
    let bus = Bus::start();
    let service = bus.bluez();
    inventory(&service, || devices(true, true));
    let failed = Rc::new(std::cell::Cell::new(false));
    let attempted = failed.clone();
    support::serve(
        &service,
        support::ADAPTER,
        "org.bluez.Adapter1",
        "<method name='StartDiscovery'/><method name='StopDiscovery'/>",
        move |method, _, reply| {
            if method == "StartDiscovery" && !attempted.replace(true) {
                reply.return_dbus_error("org.bluez.Error.NotReady", "internal diagnostics");
            } else {
                reply.return_value(None);
            }
        },
    );
    let window = open(&bus);
    wait_for(|| label(&window, "Connected")).await;
    button(&window, "Scan").emit_clicked();
    wait_for(|| failed.get() && !label(&window, "Scanning")).await;
    assert!(
        !label(&window, "Connected"),
        "passive refresh erased the failure"
    );
    assert!(label(&window, "Try again"));
    assert!(!label(&window, "internal diagnostics"));
    button(&window, "Scan").emit_clicked();
    wait_for(|| label(&window, "Connected") && label(&window, "Scanning")).await;
    assert!(!label(&window, "Try again"));
    window.close();
    wait_for(|| !window.is_visible()).await;
}

#[gtk::test]
async fn idle_status_tracks_a_saved_keyboard_without_discovery() {
    let bus = Bus::start();
    let service = bus.bluez();
    let connected = Rc::new(std::cell::Cell::new(true));
    let current = connected.clone();
    inventory(&service, move || devices(true, current.get()));
    let window = open(&bus);
    wait_for(|| label(&window, "Connected")).await;
    for (active, expected) in [(false, "Paired"), (true, "Connected")] {
        connected.set(active);
        let data = std::collections::BTreeMap::from([("Connected", active.to_variant())]);
        let args = ("org.bluez.Device1", data, Vec::<String>::new()).to_variant();
        service
            .emit_signal(
                None,
                support::DEVICE,
                "org.freedesktop.DBus.Properties",
                "PropertiesChanged",
                Some(&args),
            )
            .unwrap();
        let changed = glib::future_with_timeout(
            Duration::from_secs(1),
            wait_for(|| label(&window, expected)),
        )
        .await;
        assert!(
            changed.is_ok(),
            "saved keyboard did not refresh to {expected}"
        );
        if !active {
            assert!(button(&window, "Connect").grab_focus());
        }
    }
    assert!(button(&window, "Scan").is_focus());
    assert!(!label(&window, "Scanning"));
    window.close();
    wait_for(|| !window.is_visible()).await;
}

#[gtk::test]
async fn idle_choices_expire_when_bluez_restarts() {
    let bus = Bus::start();
    let service = bus.bluez();
    inventory(&service, || devices(false, false));
    let window = open(&bus);
    wait_for(|| label(&window, "Available")).await;
    let stale = button(&window, "Pair");
    let replacement = bus.replace_bluez(&service);
    support::adapter(&replacement);
    inventory(&replacement, || {
        support::devices_named("Travel", true, true)
    });
    let cleared = glib::future_with_timeout(
        Duration::from_secs(1),
        wait_for(|| label(&window, "Bluetooth service changed")),
    )
    .await;
    assert!(cleared.is_ok(), "idle window kept the old keyboard");
    assert!(!label(&window, "REALFORCE_1"));
    assert!(!label(&window, "Travel"));
    stale.emit_clicked();
    button(&window, "Scan").emit_clicked();
    wait_for(|| label(&window, "Travel") && label(&window, "Scanning")).await;
    assert!(label(&window, "Connected"));
    window.close();
    wait_for(|| !window.is_visible()).await;
}

#[gtk::test]
async fn daemon_loss_drops_stale_scan_results() {
    for scanning in [true, false] {
        let bus = Bus::start();
        let service = bus.bluez();
        support::adapter(&service);
        inventory(&service, || devices(false, false));
        let window = open(&bus);
        wait_for(|| label(&window, "Available")).await;
        if scanning {
            button(&window, "Scan").emit_clicked();
            wait_for(|| label(&window, "Scanning")).await;
        }
        service.close_sync(None::<&gio::Cancellable>).unwrap();
        if !scanning {
            button(&window, "Scan").emit_clicked();
        }
        wait_for(|| {
            label(&window, "Bluetooth service changed")
                || label(&window, "Bluetooth is unavailable")
        })
        .await;
        assert!(
            !label(&window, "Available"),
            "stale device still selectable while scanning = {scanning}"
        );
        assert!(button(&window, "Scan").is_sensitive());
        window.close();
        wait_for(|| !window.is_visible()).await;
    }
}

#[gtk::test]
async fn losing_bluez_during_entry_hides_the_keyboard_until_a_fresh_scan() {
    let bus = Bus::start();
    let mut radio = Radio::start(&bus);
    let window = open(&bus);
    wait_for(|| label(&window, "Available")).await;
    button(&window, "Pair").emit_clicked();
    let (agent, pair) = radio.begin().await;
    agent
        .call(
            &radio.service,
            "DisplayPasskey",
            report(support::DEVICE, 123, 1),
        )
        .await
        .unwrap();
    assert!(label(&window, "000123"));
    let new = bus.replace_bluez(&radio.service);
    support::adapter(&new);
    inventory(&new, || support::devices_named("Travel", true, true));
    wait_for(|| label(&window, "Bluetooth service changed")).await;
    assert!(!label(&window, "000123"));
    assert!(
        !label(&window, "REALFORCE_1"),
        "stale keyboard after BlueZ restart"
    );
    pair.return_value(None);
    button(&window, "Scan").emit_clicked();
    wait_for(|| label(&window, "Travel")).await;
    assert!(label(&window, "Connected"));
    window.close();
    wait_for(|| !window.is_visible()).await;
}

#[gtk::test]
async fn close_during_scan_setup_cancels_the_pending_connection() {
    use gtk::gdk::{Key, ModifierType};
    let bus = Bus::start();
    let service = bus.bluez();
    inventory(&service, || devices(true, true));
    let connection = bus.connection();
    let calls = Rc::new(std::cell::Cell::new(0));
    let attempts = calls.clone();
    let window = window::open(None, async move || {
        attempts.set(attempts.get() + 1);
        if attempts.get() == 1 {
            Bluez::on(connection.clone()).await
        } else {
            std::future::pending().await
        }
    });
    wait_for(|| label(&window, "Connected")).await;
    button(&window, "Scan").emit_clicked();
    wait_for(|| calls.get() == 2).await;
    assert!(press(&window, Key::w, ModifierType::CONTROL_MASK));
    let closed =
        glib::future_with_timeout(Duration::from_secs(1), wait_for(|| !window.is_visible())).await;
    assert!(closed.is_ok(), "Ctrl W blocked during scan setup");
}

#[gtk::test]
async fn close_during_load_does_not_wait_for_bluetooth() {
    let started = Rc::new(std::cell::Cell::new(false));
    let waiting = started.clone();
    let window = window::open(None, async move || {
        waiting.set(true);
        std::future::pending().await
    });
    wait_for(|| started.get()).await;
    window.close();
    let closed =
        glib::future_with_timeout(Duration::from_secs(1), wait_for(|| !window.is_visible())).await;
    assert!(closed.is_ok(), "Close blocked while loading Bluetooth");
}

#[gtk::test]
async fn stop_failure_preserves_the_error_and_requires_a_new_selection() {
    let bus = Bus::start();
    let service = bus.bluez();
    let connects = Rc::new(std::cell::Cell::new(0));
    let started = Rc::new(std::cell::Cell::new(false));
    let active = started.clone();
    let attempts = connects.clone();
    inventory(&service, || devices(true, false));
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
    support::serve(
        &service,
        support::ADAPTER,
        "org.bluez.Adapter1",
        "<method name='StartDiscovery'/><method name='StopDiscovery'/>",
        move |method, _, request| {
            if method == "StopDiscovery" {
                request.return_dbus_error("org.bluez.Error.Failed", "Stop failed");
            } else {
                active.set(true);
                request.return_value(None);
            }
        },
    );
    let window = open(&bus);
    wait_for(|| label(&window, "Paired")).await;
    button(&window, "Scan").emit_clicked();
    wait_for(|| label(&window, "Scanning") && started.get()).await;
    button(&window, "Connect").emit_clicked();
    wait_for(|| label(&window, "stop scanning")).await;
    assert_eq!(connects.get(), 0);
    assert!(button(&window, "Connect").is_sensitive());
    window.close();
    wait_for(|| !window.is_visible()).await;
}

fn press(window: &gtk::Window, key: gtk::gdk::Key, modifiers: gtk::gdk::ModifierType) -> bool {
    let keys = window
        .observe_controllers()
        .iter::<glib::Object>()
        .filter_map(|c| c.unwrap().downcast::<gtk::EventControllerKey>().ok())
        .find(|c| c.name().as_deref() == Some("Keyboard Pairing"))
        .expect("Missing shortcut controller");
    keys.emit_by_name("key-pressed", &[&key, &0_u32, &modifiers])
}

#[gtk::test]
async fn shortcuts_operate_the_window_and_leave_unrelated_keys_alone() {
    use gtk::gdk::{Key, ModifierType};
    let bus = Bus::start();
    let service = bus.bluez();
    inventory(&service, || devices(false, false));
    support::adapter(&service);
    let attempts = Rc::new(std::cell::Cell::new(0));
    let count = attempts.clone();
    let connection = bus.connection();
    let window = window::open(None, async move || {
        count.set(count.get() + 1);
        Bluez::on(connection.clone()).await
    });
    wait_for(|| label(&window, "Available")).await;
    assert!(!press(&window, Key::w, ModifierType::empty()));
    assert!(press(&window, Key::Escape, ModifierType::empty()));
    assert!(press(&window, Key::r, ModifierType::CONTROL_MASK));
    wait_for(|| label(&window, "Scanning")).await;
    assert_eq!(attempts.get(), 2, "Idle Escape should leave the bus alone");
    assert!(!press(&window, Key::Escape, ModifierType::CONTROL_MASK));
    assert!(press(&window, Key::Escape, ModifierType::empty()));
    wait_for(|| !label(&window, "Scanning")).await;
    assert!(press(&window, Key::w, ModifierType::CONTROL_MASK));
    wait_for(|| !window.is_visible()).await;
}

#[gtk::test]
async fn cancel_or_close_clears_the_prompt_and_waits_for_cleanup() {
    for close in [false, true] {
        let bus = Bus::start();
        let mut radio = Radio::start(&bus);
        let window = open(&bus);
        wait_for(|| label(&window, "Available")).await;
        button(&window, "Pair").emit_clicked();
        let (agent, pair) = radio.begin().await;
        agent
            .call(
                &radio.service,
                "DisplayPasskey",
                report(support::DEVICE, 123, 2),
            )
            .await
            .unwrap();
        assert!(label(&window, "000123"));
        if close {
            window.close();
        } else {
            button(&window, "Cancel").emit_clicked();
        }
        let stop = radio.receive("CancelPairing").await;
        assert!(!label(&window, "000123"));
        pair.return_dbus_error("org.bluez.Error.AuthenticationCanceled", "Canceled");
        stop.return_value(None);
        radio.end(&agent).await;
        if !close {
            wait_for(|| label(&window, "Pairing canceled")).await;
            assert!(button(&window, "Pair").is_sensitive());
            window.close();
        }
        wait_for(|| !window.is_visible()).await;
    }
}

use crate::pairing::{Radio, report};

#[gtk::test]
async fn pair_while_scanning_and_show_all_six_digits_until_bluez_finishes() {
    let bus = Bus::start();
    let mut radio = Radio::start(&bus);
    support::adapter(&radio.service);
    let window = open(&bus);
    wait_for(|| label(&window, "Available")).await;
    button(&window, "Scan").emit_clicked();
    wait_for(|| label(&window, "Scanning")).await;
    button(&window, "Pair").emit_clicked();
    let (agent, pair) = radio.begin().await;
    assert!(label(&window, "REALFORCE_1"));
    assert!(label(&window, "hci0/4455"));
    assert!(button(&window, "Cancel").is_sensitive());
    for count in [0, 3, 6] {
        if count == 3 {
            assert!(press(
                &window,
                gtk::gdk::Key::r,
                gtk::gdk::ModifierType::CONTROL_MASK
            ));
        }
        agent
            .call(
                &radio.service,
                "DisplayPasskey",
                report(support::DEVICE, 42, count),
            )
            .await
            .unwrap();
        assert!(label(&window, "000042"));
        assert!(label(&window, &format!("{count} of 6")));
        assert!(label(&window, "Enter"));
        assert!(button(&window, "Cancel").is_focus());
        assert!(!label(&window, "Scan"));
    }
    agent
        .call(&radio.service, "Cancel", ().to_variant())
        .await
        .unwrap();
    assert!(!label(&window, "000042"));
    radio.paired.set(true);
    pair.return_value(None);
    radio.end(&agent).await;
    wait_for(|| label(&window, "Connected")).await;
    assert!(!label(&window, "000042"));
    window.close();
    wait_for(|| !window.is_visible()).await;
}

#[gtk::test]
async fn connect_saved_keyboard_without_new_pairing_or_a_code() {
    let bus = Bus::start();
    let service = bus.bluez();
    let connected = Rc::new(std::cell::Cell::new(false));
    let active = connected.clone();
    inventory(&service, move || devices(true, active.get()));
    support::serve(
        &service,
        support::DEVICE,
        "org.bluez.Device1",
        "<method name='Connect'/>",
        move |_, _, reply| {
            connected.set(true);
            reply.return_value(None);
        },
    );
    let window = open(&bus);
    wait_for(|| label(&window, "Paired")).await;
    button(&window, "Connect").emit_clicked();
    wait_for(|| label(&window, "Connected")).await;
    assert!(!label(&window, "Enter"));
    assert!(!label(&window, "Paired"));
    window.close();
    wait_for(|| !window.is_visible()).await;
}

#[gtk::test]
async fn retry_after_the_bluetooth_service_starts() {
    let bus = Bus::start();
    let window = open(&bus);
    wait_for(|| label(&window, "Bluetooth is unavailable")).await;
    let service = bus.bluez();
    inventory(&service, || devices(false, false));
    support::adapter(&service);
    button(&window, "Scan").emit_clicked();
    wait_for(|| label(&window, "REALFORCE_1")).await;
    assert!(!label(&window, "Bluetooth is unavailable"));
    assert!(button(&window, "Pair").is_sensitive());
    window.close();
    wait_for(|| !window.is_visible()).await;
}

fn widgets(root: &impl IsA<gtk::Widget>) -> Vec<gtk::Widget> {
    let mut next = root.first_child();
    let mut result = Vec::new();
    while let Some(node) = next {
        next = node.next_sibling();
        if node.is_visible() && node.is_child_visible() {
            result.push(node.clone());
            result.extend(widgets(&node));
        }
    }
    result
}

fn label(window: &gtk::Window, word: &str) -> bool {
    widgets(window)
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Label>().ok())
        .any(|l| l.text().contains(word))
}

fn button(window: &gtk::Window, action: &str) -> gtk::Button {
    widgets(window)
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Button>().ok())
        .find(|b| b.label().is_some_and(|s| s.replace('_', "") == action))
        .unwrap_or_else(|| panic!("Missing {action}"))
}

async fn wait_for(condition: impl Fn() -> bool) {
    glib::future_with_timeout(Duration::from_secs(4), async {
        while !condition() {
            glib::timeout_future(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("Window did not reach the expected state");
}

fn open(bus: &Bus) -> gtk::Window {
    let connection = bus.connection();
    window::open(None, async move || Bluez::on(connection.clone()).await)
}

#[gtk::test]
async fn stopping_an_empty_scan_suggests_checking_pairing_mode() {
    let bus = Bus::start();
    let service = bus.bluez();
    support::adapter(&service);
    inventory(&service, support::empty_inventory);
    let window = open(&bus);
    wait_for(|| !label(&window, "Looking for")).await;
    button(&window, "Scan").emit_clicked();
    wait_for(|| label(&window, "Scanning")).await;
    button(&window, "Stop").emit_clicked();
    wait_for(|| !label(&window, "Scanning")).await;
    assert!(label(
        &window,
        "No keyboards found. Check pairing mode and scan again."
    ));
    window.close();
    wait_for(|| !window.is_visible()).await;
}

#[gtk::test]
async fn scan_lists_keyboards_and_close_stops_discovery() {
    let bus = Bus::start();
    let service = bus.bluez();
    let log = Rc::new(RefCell::new(Vec::new()));
    let trace = log.clone();
    support::serve(
        &service,
        support::ADAPTER,
        "org.bluez.Adapter1",
        "<method name='StartDiscovery'/><method name='StopDiscovery'/>",
        move |name, _, request| {
            trace.borrow_mut().push(name.to_owned());
            request.return_value(None);
        },
    );
    inventory(&service, || devices(true, true));
    let window = open(&bus);
    wait_for(|| label(&window, "REALFORCE_1")).await;
    assert!(label(&window, "Connected"));
    assert!(log.borrow().is_empty());
    button(&window, "Scan").emit_clicked();
    wait_for(|| label(&window, "Scanning") && log.borrow().len() == 1).await;
    button(&window, "Stop").emit_clicked();
    wait_for(|| log.borrow().len() == 2 && !label(&window, "Scanning")).await;
    assert!(!label(&window, "No keyboards found"));
    assert!(label(&window, "Connected"));
    button(&window, "Scan").emit_clicked();
    wait_for(|| log.borrow().len() == 3).await;
    window.close();
    wait_for(|| !window.is_visible()).await;
    assert_eq!(
        *log.borrow(),
        [
            "StartDiscovery",
            "StopDiscovery",
            "StartDiscovery",
            "StopDiscovery"
        ]
    );
}
