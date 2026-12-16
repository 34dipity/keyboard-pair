use crate::support::{self, inventory, run};
use gio::glib::{prelude::*, variant::ObjectPath};
use keyboard_pair::bluez::{Bluez, Error};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

#[test]
fn stop_only_started_sessions_and_preserve_both_failures() {
    for stop_fails in [false, true] {
        run(async |bus| {
            let service = bus.bluez();
            let calls = Rc::new(RefCell::new(Vec::new()));
            let mut adapters = BTreeMap::new();
            for index in 0..4 {
                let path = ObjectPath::try_from(format!("/org/bluez/hci{index}")).unwrap();
                let props = BTreeMap::from([("Powered", (index != 1).to_variant())]);
                let log = calls.clone();
                support::serve(
                    &service,
                    &path,
                    "org.bluez.Adapter1",
                    "<method name='StartDiscovery'/><method name='StopDiscovery'/>",
                    move |method, _, reply| {
                        log.borrow_mut().push((index, method.to_owned()));
                        match (index, method) {
                            (3, "StartDiscovery") => {
                                reply.return_dbus_error("org.bluez.Error.NotReady", "Not ready")
                            }
                            (0, "StopDiscovery") if stop_fails => {
                                reply.return_dbus_error("org.bluez.Error.Failed", "Failed")
                            }
                            _ => reply.return_value(None),
                        }
                    },
                );
                adapters.insert(path, BTreeMap::from([("org.bluez.Adapter1", props)]));
            }
            inventory(&service, move || (&adapters,).to_variant());
            let client = Bluez::on(bus.connection()).await.unwrap();
            let error = client
                .scan(std::future::pending(), |_| {
                    panic!("Scan started with a missing session")
                })
                .await
                .unwrap_err();
            let log = calls.borrow();
            let indices = |method: &str| {
                log.iter()
                    .filter_map(|(index, called)| (method == called).then_some(*index))
                    .collect::<Vec<_>>()
            };
            assert_eq!(indices("StartDiscovery"), [0, 2, 3]);
            let mut stopped = indices("StopDiscovery");
            stopped.sort();
            assert_eq!(stopped, [0, 2]);
            assert_eq!(log.len(), 5);
            if stop_fails {
                let Error::Cleanup(start, stop) = error else {
                    panic!("Lost cleanup error: {error}")
                };
                assert!(matches!(*start, Error::Call("StartDiscovery", _)));
                assert!(matches!(*stop, Error::StopScan(_)));
            } else {
                assert!(matches!(error, Error::Call("StartDiscovery", _)));
            }
        });
    }
}
