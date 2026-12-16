use crate::devices::{InvalidSnapshot, Inventory};
use gio::glib::{self, Variant, prelude::*};
use gio::{DBusCallFlags, DBusConnection};

const CONTROL_MS: i32 = 5_000;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Bluetooth is unavailable. Start the Bluetooth service and try again.")]
    Unavailable(#[source] glib::Error),
    #[error("Bluetooth could not complete {0}. Try again.")]
    Call(&'static str, #[source] glib::Error),
    #[error(transparent)]
    Invalid(#[from] InvalidSnapshot),
}

pub struct Bluez {
    connection: DBusConnection,
    service: String,
}

impl Bluez {
    pub async fn on(connection: DBusConnection) -> Result<Self, Error> {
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
        Ok(Self {
            connection,
            service,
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
        self.connection
            .call_future(
                Some(&self.service),
                path,
                interface,
                method,
                parameters,
                None,
                DBusCallFlags::NO_AUTO_START,
                timeout,
            )
            .await
            .map_err(|source| Error::Call(method, source))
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
        Ok(Inventory::decode(&reply)?)
    }
}
