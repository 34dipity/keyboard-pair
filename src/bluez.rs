mod discovery;
mod pairing;

use crate::devices::{InvalidSnapshot, Inventory, Keyboard, Link};
use gio::glib::{self, Variant, prelude::*};
use gio::prelude::CancellableExt;
use gio::{DBusCallFlags, DBusConnection};

const CONTROL_MS: i32 = 5_000;
const BUS_CLIENT: gio::DBusConnectionFlags = gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
    .union(gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Could not prepare the pairing window.")]
    Agent,
    #[error("Pairing canceled.")]
    Cancelled,
    #[error("Pairing timed out. Put the keyboard in pairing mode and try again.")]
    PairTimeout(#[source] glib::Error),
    #[error("No Bluetooth adapter found. Check the adapter and try again.")]
    NoRadio,
    #[error("Turn on Bluetooth in system settings and try again.")]
    PoweredOff,
    #[error("Could not stop scanning. Check Bluetooth and select the keyboard again.")]
    StopScan(#[source] glib::Error),
    #[error("{0} Cleanup failed. {1}")]
    Cleanup(Box<Error>, Box<Error>),
    #[error("Keyboard unavailable. Wake it up and scan again.")]
    Missing,
    #[error("The keyboard is blocked in Bluetooth settings.")]
    Blocked,
    #[error("The keyboard needs pairing. Scan again to select it.")]
    NotSaved,
    #[error("The keyboard is paired but disconnected. Wake it up and try again.")]
    Disconnected,
    #[error("Bluetooth is unavailable. Start the Bluetooth service and try again.")]
    Unavailable(#[source] glib::Error),
    #[error("The Bluetooth service changed or stopped. Scan again to select the keyboard.")]
    ServiceLost,
    #[error("{}. Try again.", call_failure(.0))]
    Call(&'static str, #[source] glib::Error),
    #[error("{0}")]
    Operation(&'static str, #[source] glib::Error),
    #[error(transparent)]
    Invalid(#[from] InvalidSnapshot),
}

fn call_failure(method: &str) -> &'static str {
    match method {
        "StartDiscovery" => "Could not start scanning",
        "GetManagedObjects" => "Could not read the keyboard list",
        "RegisterAgent" => "Could not prepare the pairing code",
        "UnregisterAgent" => "Could not stop receiving pairing codes",
        "CancelPairing" => "Could not cancel pairing",
        "Pair" => "Pairing failed",
        "Connect" => "Connection failed",
        _ => "Bluetooth request failed",
    }
}

impl Error {
    fn call(method: &'static str, source: glib::Error) -> Self {
        if method == "StopDiscovery" {
            return Self::StopScan(source);
        }
        if method == "Pair"
            && (source.matches(gio::IOErrorEnum::TimedOut)
                || source.matches(gio::DBusError::NoReply)
                || source.matches(gio::DBusError::TimedOut)
                || source.matches(gio::DBusError::Timeout))
        {
            return Self::PairTimeout(source);
        }
        let name = gio::DBusError::remote_error(&source);
        let message = match (method, name.as_deref()) {
            ("Connect", Some("org.bluez.Error.NotReady")) => {
                "Check that the adapter is on in Bluetooth settings and try again."
            }
            ("Connect", Some("org.bluez.Error.InProgress")) => {
                "A connection is in progress. Wait a moment and check the keyboard status."
            }
            ("Connect", Some("org.bluez.Error.Failed")) => {
                "Could not connect. Wake the keyboard and try again."
            }
            ("Pair", Some("org.bluez.Error.AlreadyExists")) => {
                "Scan again to check whether the keyboard is already paired."
            }
            ("Pair", Some("org.bluez.Error.InvalidArguments")) => {
                "Bluetooth rejected the pairing request. Check the keyboard in Bluetooth settings."
            }
            ("Pair", Some("org.bluez.Error.Failed")) => {
                "Pairing failed. Put the keyboard in pairing mode and scan again."
            }
            ("Pair", Some("org.bluez.Error.AuthenticationFailed")) => {
                "Pairing failed. Try again, type all six digits, and press Enter."
            }
            ("Pair", Some("org.bluez.Error.AuthenticationRejected")) => {
                "Pairing declined. Put the keyboard in pairing mode and try again."
            }
            ("Pair", Some("org.bluez.Error.AuthenticationTimeout")) => {
                "Pairing timed out. Put the keyboard in pairing mode and try again."
            }
            ("Pair", Some("org.bluez.Error.AuthenticationCanceled")) => "Pairing canceled.",
            ("Pair", Some("org.bluez.Error.ConnectionAttemptFailed")) => {
                "Could not reach the keyboard. Wake it up and scan again."
            }
            _ => return Self::Call(method, source),
        };
        Self::Operation(message, source)
    }
}

pub struct Bluez {
    connection: DBusConnection,
    service: String,
    lost: gio::Cancellable,
    _watch: gio::SignalSubscription,
    closed: Option<glib::SignalHandlerId>,
}

impl Drop for Bluez {
    fn drop(&mut self) {
        if let Some(handler) = self.closed.take() {
            self.connection.disconnect(handler);
        }
    }
}

fn finish<T>(result: Result<T, Error>, cleanup: Result<(), Error>) -> Result<T, Error> {
    match (result, cleanup) {
        (result, Ok(())) => result,
        (Ok(_), Err(error)) => Err(error),
        (Err(Error::ServiceLost), Err(Error::ServiceLost)) => Err(Error::ServiceLost),
        (Err(first), Err(last)) => Err(Error::Cleanup(Box::new(first), Box::new(last))),
    }
}

impl Bluez {
    pub(crate) async fn service_lost(&self) {
        use gio::prelude::CancellableExtManual;
        self.lost.future().await;
    }

    async fn refresh(&self, selected: &Keyboard) -> Result<Keyboard, Error> {
        self.inventory()
            .await?
            .keyboards
            .into_iter()
            .find(|k| k.path == selected.path)
            .ok_or(Error::Missing)
    }

    pub async fn connect(&self, selected: &Keyboard) -> Result<Keyboard, Error> {
        let current = self.refresh(selected).await?;
        match current.link {
            Link::Disabled => return Err(Error::PoweredOff),
            Link::Blocked => return Err(Error::Blocked),
            Link::Available => return Err(Error::NotSaved),
            Link::Connected => return Ok(current),
            Link::Saved => {}
        }
        match self
            .call(&current.path, "org.bluez.Device1", "Connect", None, 30_000)
            .await
        {
            Ok(_) => {}
            Err(Error::Call(_, source))
                if gio::DBusError::remote_error(&source).as_deref()
                    == Some("org.bluez.Error.AlreadyConnected") => {}
            Err(error) => return Err(error),
        }
        let after = self.refresh(&current).await?;
        if after.link != Link::Connected {
            return Err(Error::Disconnected);
        }
        Ok(after)
    }

    pub async fn system() -> Result<Self, Error> {
        let address =
            gio::dbus_address_get_for_bus_sync(gio::BusType::System, None::<&gio::Cancellable>)
                .map_err(Error::Unavailable)?;
        let connection = DBusConnection::for_address_future(&address, BUS_CLIENT, None)
            .await
            .map_err(Error::Unavailable)?;
        Self::on(connection).await
    }

    pub async fn on(connection: DBusConnection) -> Result<Self, Error> {
        let lost = gio::Cancellable::new();
        let changed = lost.clone();
        let watch = connection.subscribe_to_signal(
            Some("org.freedesktop.DBus"),
            Some("org.freedesktop.DBus"),
            Some("NameOwnerChanged"),
            Some("/org/freedesktop/DBus"),
            Some("org.bluez"),
            gio::DBusSignalFlags::NONE,
            move |_| changed.cancel(),
        );
        let reply = connection
            .call_future(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "GetNameOwner",
                Some(&("org.bluez",).to_variant()),
                None,
                DBusCallFlags::NONE,
                CONTROL_MS,
            )
            .await
            .map_err(Error::Unavailable)?;
        let (service,) = reply.get::<(String,)>().ok_or(InvalidSnapshot)?;
        let gone = lost.clone();
        let closed = connection.connect_closed(move |_, _, _| gone.cancel());
        Ok(Self {
            connection,
            service,
            lost,
            _watch: watch,
            closed: Some(closed),
        })
    }

    async fn call(
        &self,
        path: &str,
        interface: &str,
        method: &'static str,
        parameters: Option<&Variant>,
        timeout: i32,
    ) -> Result<Variant, Error> {
        let reply = self.connection.call_future(
            Some(&self.service),
            path,
            interface,
            method,
            parameters,
            None,
            DBusCallFlags::NO_AUTO_START,
            timeout,
        );
        gio::CancellableFuture::new(reply, self.lost.clone())
            .await
            .map_err(|_| Error::ServiceLost)?
            .map_err(|source| Error::call(method, source))
    }

    pub async fn inventory(&self) -> Result<Inventory, Error> {
        let reply = self
            .call(
                "/",
                "org.freedesktop.DBus.ObjectManager",
                "GetManagedObjects",
                None,
                CONTROL_MS,
            )
            .await?;
        active_inventory(&reply)
    }
}

fn active_inventory(reply: &Variant) -> Result<Inventory, Error> {
    let snapshot = Inventory::decode(reply)?;
    if !snapshot.has_adapter {
        return Err(Error::NoRadio);
    }
    if snapshot.powered.is_empty() {
        return Err(Error::PoweredOff);
    }
    Ok(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gio::glib::variant::ObjectPath;
    use std::collections::BTreeMap;

    #[test]
    fn call_failures_describe_the_user_action_without_remote_details() {
        for (method, hint) in [
            ("StartDiscovery", "start scanning"),
            ("GetManagedObjects", "read the keyboard list"),
            ("RegisterAgent", "prepare the pairing code"),
            ("UnregisterAgent", "stop receiving pairing codes"),
            ("CancelPairing", "cancel pairing"),
            ("Pair", "Pairing failed"),
            ("Connect", "Connection failed"),
            ("UnknownOperation", "Bluetooth request failed"),
        ] {
            let source = glib::Error::new(gio::IOErrorEnum::Failed, "123456");
            let message = Error::call(method, source).to_string();
            assert!(message.contains(hint), "{method}: {message}");
            assert!(message.contains("Try again"), "{method}: {message}");
            assert!(!message.contains("123456"));
        }
    }

    #[test]
    fn adapter_readiness_uses_the_current_snapshot() {
        let mut radios = BTreeMap::new();
        let empty = (radios.clone(),).to_variant();
        assert!(matches!(active_inventory(&empty), Err(Error::NoRadio)));
        for (index, powered) in [(0, false), (1, true)] {
            let radio = ObjectPath::try_from(format!("/org/bluez/hci{index}")).unwrap();
            let properties = BTreeMap::from([("Powered", powered.to_variant())]);
            radios.insert(radio, BTreeMap::from([("org.bluez.Adapter1", properties)]));
            let state = active_inventory(&(radios.clone(),).to_variant());
            if powered {
                let adapters = state.unwrap().powered;
                assert_eq!(adapters.len(), 1);
                assert_eq!(adapters[0].as_str(), "/org/bluez/hci1");
            } else {
                assert!(matches!(state, Err(Error::PoweredOff)));
            }
        }
    }
}
