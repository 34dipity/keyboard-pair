use super::{Bluez, CONTROL_MS, Error, Keyboard, Link, finish};
use crate::passkey::Passkey;
use futures::{FutureExt, pin_mut, select_biased};
use gio::glib::{Variant, prelude::*, variant::ObjectPath};
use std::rc::Rc;

const MANAGER: &str = "org.bluez.AgentManager1";
const AGENT: &str = "org.bluez.Agent1";
const DEVICE: &str = "org.bluez.Device1";
const INTERFACE: &str = r#"
<node>
  <interface name="org.bluez.Agent1">
    <method name="Cancel"/>
    <method name="DisplayPasskey">
      <arg type="o"/><arg type="u"/><arg type="q"/>
    </method>
    <method name="DisplayPinCode">
      <arg type="o"/><arg type="s"/>
    </method>
  </interface>
</node>"#;

type Display = Rc<dyn Fn(Option<Passkey>)>;

fn code_for(path: &ObjectPath, method: &str, message: &Variant) -> Option<Passkey> {
    let (device, code) = match method {
        "DisplayPasskey" => {
            let (device, value, entered) = message.get::<(ObjectPath, u32, u16)>()?;
            (device, Passkey::number(value, entered)?)
        }
        "DisplayPinCode" => {
            let (device, value) = message.get::<(ObjectPath, String)>()?;
            (device, Passkey::pin(&value)?)
        }
        _ => return None,
    };
    (device == *path).then_some(code)
}

impl Bluez {
    fn export(
        &self,
        path: &ObjectPath,
        keyboard: &Keyboard,
        show: Display,
    ) -> Result<gio::RegistrationId, Error> {
        let info = gio::DBusNodeInfo::for_xml(INTERFACE)
            .map_err(|_| Error::Agent)?
            .lookup_interface(AGENT)
            .ok_or(Error::Agent)?;
        let service = self.service.clone();
        let target = keyboard.path.clone();
        self.connection
            .register_object(path, &info)
            .method_call(move |_, sender, _, _, method, args, request| {
                if sender == Some(service.as_str()) && method == "Cancel" {
                    show(None);
                    request.return_value(None);
                } else if sender == Some(service.as_str())
                    && let Some(code) = code_for(&target, method, &args)
                {
                    show(Some(code));
                    request.return_value(None);
                } else {
                    request.return_dbus_error(
                        "org.bluez.Error.Rejected",
                        "Unexpected pairing request",
                    );
                }
            })
            .build()
            .map_err(|_| Error::Agent)
    }

    pub async fn pair(
        &self,
        selected: &Keyboard,
        display: impl Fn(Option<Passkey>) + 'static,
        cancel: impl Future<Output = ()>,
    ) -> Result<Keyboard, Error> {
        let current = self.refresh(selected).await?;
        if current.link != Link::Available || selected.link != Link::Available {
            return self.connect(&current).await;
        }
        let path = ObjectPath::try_from("/app/keyboard_pair/agent").map_err(|_| Error::Agent)?;
        let show: Display = Rc::new(display);
        let registration = self.export(&path, &current, show.clone())?;
        let result = self.request(&current, &path, &show, cancel).await;
        let cleanup = self
            .connection
            .unregister_object(registration)
            .map_err(|_| Error::Agent);
        finish(result, cleanup)?;
        self.connect(selected).await
    }

    async fn request(
        &self,
        keyboard: &Keyboard,
        agent: &ObjectPath,
        show: &Display,
        cancel: impl Future<Output = ()>,
    ) -> Result<(), Error> {
        let registration = (agent, "DisplayOnly").to_variant();
        self.call(
            "/org/bluez",
            MANAGER,
            "RegisterAgent",
            Some(&registration),
            CONTROL_MS,
        )
        .await?;
        let pair = self
            .call(&keyboard.path, DEVICE, "Pair", None, 90_000)
            .fuse();
        let cancel = cancel.fuse();
        pin_mut!(pair, cancel);
        let result = select_biased! {
            reply = pair => reply.map(|_| ()),
            () = cancel => Err(Error::Cancelled),
        };
        show(None);
        let result = if matches!(result, Err(Error::Cancelled)) {
            let stop = self
                .call(&keyboard.path, DEVICE, "CancelPairing", None, CONTROL_MS)
                .await;
            finish(result, stop.map(|_| ()))
        } else {
            result
        };
        let removal = (agent,).to_variant();
        let cleanup = self
            .call(
                "/org/bluez",
                MANAGER,
                "UnregisterAgent",
                Some(&removal),
                CONTROL_MS,
            )
            .await;
        finish(result, cleanup.map(|_| ()))
    }
}
