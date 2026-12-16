use super::{Bluez, CONTROL_MS, Error, Inventory, finish};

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
            for adapter in adapters {
                self.call(&adapter, ADAPTER, "StartDiscovery", None, CONTROL_MS)
                    .await?;
                active.push(adapter);
            }
            if !report(self.inventory().await?)? {
                until.await;
            }
            Ok(())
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
}
