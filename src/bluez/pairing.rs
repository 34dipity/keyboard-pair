#[cfg(test)]
mod tests;

use super::{Bluez, CONTROL_MS, Error, Keyboard, Link, finish};
use crate::passkey::Passkey;
use futures::{FutureExt, pin_mut, select_biased};
use gio::glib::{Variant, prelude::*, variant::ObjectPath};
use std::{cell::Cell, rc::Rc};

const MANAGER: &str = "org.bluez.AgentManager1";
const AGENT: &str = "org.bluez.Agent1";
const DEVICE: &str = "org.bluez.Device1";
const INTERFACE: &str = r#"
<node>
  <interface name="org.bluez.Agent1">
    <method name="Cancel"/>
    <method name="Release"/>
    <method name="DisplayPasskey">
      <arg type="o"/><arg type="u"/><arg type="q"/>
    </method>
    <method name="DisplayPinCode">
      <arg type="o"/><arg type="s"/>
    </method>
  </interface>
</node>"#;

#[derive(Clone, Copy, PartialEq)]
enum Challenge {
    Legacy,
    Number(u32),
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Idle,
    Pairing(Option<Challenge>),
    Released,
}

struct Prompt {
    show: Box<dyn Fn(Option<Passkey>)>,
    phase: Cell<Phase>,
}

impl Prompt {
    fn receive(&self, target: &ObjectPath, method: &str, args: &Variant) -> bool {
        match (method, self.phase.get()) {
            ("Cancel", Phase::Pairing(_)) => {
                self.phase.set(Phase::Idle);
                (self.show)(None);
            }
            ("Cancel", _) => {}
            ("Release", _) => {
                self.phase.set(Phase::Released);
                (self.show)(None);
            }
            (_, Phase::Pairing(previous)) => {
                let Some((code, challenge)) = code_for(target, method, args) else {
                    return false;
                };
                match previous {
                    None => {}
                    Some(Challenge::Number(n)) if challenge == Challenge::Number(n) => {}
                    _ => return false,
                }
                self.phase.set(Phase::Pairing(Some(challenge)));
                (self.show)(Some(code));
            }
            _ => return false,
        }
        true
    }
}

fn code_for(path: &ObjectPath, method: &str, message: &Variant) -> Option<(Passkey, Challenge)> {
    let (device, code, challenge) = match method {
        "DisplayPasskey" => {
            let (device, value, entered) = message.get::<(ObjectPath, u32, u16)>()?;
            (
                device,
                Passkey::number(value, entered)?,
                Challenge::Number(value),
            )
        }
        "DisplayPinCode" => {
            let (device, value) = message.get::<(ObjectPath, String)>()?;
            (device, Passkey::pin(&value)?, Challenge::Legacy)
        }
        _ => return None,
    };
    (device == *path).then_some((code, challenge))
}

fn cleanup(reply: Result<Variant, Error>) -> Result<(), Error> {
    match reply {
        Ok(_) => Ok(()),
        Err(Error::Call(_, source))
            if gio::DBusError::remote_error(&source).as_deref()
                == Some("org.bluez.Error.DoesNotExist") =>
        {
            Ok(())
        }
        Err(error) => Err(error),
    }
}

impl Bluez {
    fn export(
        &self,
        path: &ObjectPath,
        keyboard: &Keyboard,
        prompt: Rc<Prompt>,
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
                if sender == Some(service.as_str()) && prompt.receive(&target, method, &args) {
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
        let cancel = cancel.fuse();
        pin_mut!(cancel);
        let current = select_biased! {
            () = cancel => return Err(Error::Cancelled),
            reply = self.refresh(selected).fuse() => reply?,
        };
        if current.link == Link::Available && selected.link == Link::Available {
            self.with_agent(&current, display, cancel.as_mut()).await?;
        }
        select_biased! {
            () = cancel => Err(Error::Cancelled),
            reply = self.connect(&current).fuse() => reply,
        }
    }

    async fn with_agent(
        &self,
        current: &Keyboard,
        display: impl Fn(Option<Passkey>) + 'static,
        cancel: impl Future<Output = ()>,
    ) -> Result<(), Error> {
        let path = ObjectPath::try_from("/app/keyboard_pair/agent").map_err(|_| Error::Agent)?;
        let prompt = Rc::new(Prompt {
            show: Box::new(display),
            phase: Cell::new(Phase::Idle),
        });
        let registration = self.export(&path, current, prompt.clone())?;
        let result = self.request(current, &path, &prompt, cancel).await;
        let cleanup = self
            .connection
            .unregister_object(registration)
            .map_err(|_| Error::Agent);
        finish(result, cleanup)
    }

    async fn request(
        &self,
        keyboard: &Keyboard,
        agent: &ObjectPath,
        prompt: &Prompt,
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
        if prompt.phase.get() == Phase::Released {
            return Err(Error::Agent);
        }
        pin_mut!(cancel);
        let result = if cancel.as_mut().now_or_never().is_some() {
            Err(Error::Cancelled)
        } else {
            self.pair_active(keyboard, prompt, cancel).await
        };
        if prompt.phase.get() == Phase::Released {
            return result;
        }
        let removal = (agent,).to_variant();
        let unregister = self
            .call(
                "/org/bluez",
                MANAGER,
                "UnregisterAgent",
                Some(&removal),
                CONTROL_MS,
            )
            .await;
        finish(result, cleanup(unregister))
    }

    async fn pair_active(
        &self,
        keyboard: &Keyboard,
        prompt: &Prompt,
        cancel: impl Future<Output = ()>,
    ) -> Result<(), Error> {
        prompt.phase.set(Phase::Pairing(None));
        let pair = self
            .call(&keyboard.path, DEVICE, "Pair", None, 90_000)
            .fuse();
        let cancel = cancel.fuse();
        pin_mut!(pair, cancel);
        let result = select_biased! {
            reply = pair => reply.map(|_| ()),
            () = cancel => Err(Error::Cancelled),
        };
        if prompt.phase.get() == Phase::Released {
            return result;
        }
        prompt.phase.set(Phase::Idle);
        (prompt.show)(None);
        if matches!(result, Err(Error::Cancelled | Error::PairTimeout(_))) {
            let stop = self
                .call(&keyboard.path, DEVICE, "CancelPairing", None, CONTROL_MS)
                .await;
            finish(result, cleanup(stop))
        } else {
            result
        }
    }
}
