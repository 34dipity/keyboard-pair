use crate::support::{self, devices, inventory, run};
use futures::{StreamExt, channel::mpsc};
use gio::{
    DBusCallFlags, DBusConnection,
    glib::{self, prelude::*, variant::ObjectPath},
};
use std::{process::Child, time::Duration};

const ROOT: &str = "/org/a11y/atspi/accessible/root";

struct Window(Child);

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.0.kill();
        self.0.wait().unwrap();
    }
}

#[test]
fn screen_readers_can_identify_each_keyboard_action() {
    for (saved, action) in [(false, "Pair"), (true, "Connect")] {
        run(async |bus| {
            let bluez = bus.bluez();
            inventory(&bluez, move || devices(saved, false));
            let registry = bus.service("org.a11y.atspi.Registry");
            let (send, mut apps) = mpsc::unbounded();
            support::serve(
                &registry,
                ROOT,
                "org.a11y.atspi.Socket",
                "<method name='Embed'><arg type='(so)'/><arg type='(so)' direction='out'/></method>",
                move |_, _, request| {
                    let app = request.sender().unwrap().to_string();
                    let parent = (
                        "org.a11y.atspi.Registry",
                        ObjectPath::try_from(ROOT).unwrap(),
                    );
                    request.return_value(Some(&(parent,).to_variant()));
                    send.unbounded_send(app).unwrap();
                },
            );
            let _window = Window(bus.gui().spawn().unwrap());
            let names = glib::future_with_timeout(Duration::from_secs(4), async {
                let app = apps.next().await.unwrap();
                loop {
                    let names = names(&registry, &app).await;
                    if names.iter().any(|n| n == "REALFORCE_1")
                        && names.iter().any(|n| n.starts_with(action))
                    {
                        break names;
                    }
                    glib::timeout_future(Duration::from_millis(15)).await;
                }
            })
            .await
            .expect("Keyboard actions missing from the AT-SPI tree");
            assert!(
                names.contains(&format!("{action} REALFORCE_1 hci0/4455")),
                "Missing device label in {names:?}"
            );
        });
    }
}

async fn names(bus: &DBusConnection, app: &str) -> Vec<String> {
    let mut stack = vec![ObjectPath::try_from(ROOT).unwrap()];
    let mut names = Vec::new();
    let interface = "org.a11y.atspi.Accessible";
    while let Some(path) = stack.pop() {
        let invoke = |interface, method, args| {
            bus.call_future(
                Some(app),
                &path,
                interface,
                method,
                args,
                None,
                DBusCallFlags::NO_AUTO_START,
                2000,
            )
        };
        let Ok(children) = invoke(interface, "GetChildren", None).await else {
            continue;
        };
        let (children,) = children.get::<(Vec<(String, ObjectPath)>,)>().unwrap();
        stack.extend(children.into_iter().map(|(_, child)| child));
        let args = (interface, "Name").to_variant();
        if let Ok(reply) = invoke("org.freedesktop.DBus.Properties", "Get", Some(&args)).await {
            let (name,) = reply.get::<(glib::Variant,)>().unwrap();
            names.push(name.get::<String>().unwrap());
        }
    }
    names
}
