mod support;

use keyboard_pair::{bluez::Bluez, devices::Link};
use support::{devices, inventory, run};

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
