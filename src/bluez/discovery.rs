use super::{Bluez, CONTROL_MS, Error, Inventory, finish};
use futures::{FutureExt, StreamExt, channel::mpsc, pin_mut, select_biased};
use std::cell::RefCell;

const ADAPTER: &str = "org.bluez.Adapter1";

impl Bluez {
    pub async fn scan(
        &self,
        until: impl Future<Output = ()>,
        mut report: impl FnMut(Inventory) -> Result<bool, Error>,
    ) -> Result<(), Error> {
        let adapters = self.inventory().await?.powered;
        let mut active = Vec::new();
        let mut result = async {
            let until = until.fuse();
            pin_mut!(until);
            for adapter in adapters {
                if until.as_mut().now_or_never().is_some() {
                    return Ok(());
                }
                self.call(&adapter, ADAPTER, "StartDiscovery", None, CONTROL_MS)
                    .await?;
                active.push(adapter);
            }
            self.observe(until, |state| Ok(report(state)?.then_some(())))
                .await
        }
        .await;
        for adapter in active {
            let stopped = self
                .call(&adapter, ADAPTER, "StopDiscovery", None, CONTROL_MS)
                .await
                .map(|_| ());
            result = finish(result, stopped);
        }
        result
    }

    pub(crate) async fn observe<T>(
        &self,
        until: impl Future<Output = T>,
        mut report: impl FnMut(Inventory) -> Result<Option<T>, Error>,
    ) -> Result<T, Error> {
        let watch = async {
            let (tx, mut changes) = mpsc::channel(0);
            let tx = RefCell::new(tx);
            let _signals = self.connection.subscribe_to_signal(
                Some(&self.service),
                None,
                None,
                None,
                None,
                gio::DBusSignalFlags::NONE,
                move |signal| {
                    if matches!(
                        signal.signal_name,
                        "InterfacesAdded" | "InterfacesRemoved" | "PropertiesChanged"
                    ) {
                        let _ = tx.borrow_mut().try_send(());
                    }
                },
            );
            let mut previous = None;
            loop {
                let view = self.inventory().await?;
                if previous.as_ref() != Some(&view) {
                    if let Some(done) = report(view.clone())? {
                        return Ok(done);
                    }
                    previous = Some(view);
                }
                select_biased! {
                    () = self.service_lost().fuse() => return Err(Error::ServiceLost),
                    _ = changes.next() => {}
                }
            }
        };
        select_biased! {
            done = until.fuse() => Ok(done),
            result = watch.fuse() => result,
        }
    }
}
