mod support;

use keyboard_pair::{bluez::Bluez, devices::Link};
use support::{devices, inventory, run};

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
