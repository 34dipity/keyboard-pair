mod support;

use keyboard_pair::{bluez::Bluez, devices::Link};
use support::{devices, inventory, run};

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
